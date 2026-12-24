// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! An SSH tunnel: a local port on 127.0.0.1 forwarded through the SSH server.
use super::{Endpoint, SshAuth, Target};
use crate::error::{AppError, ErrorKind, Result};
use async_recursion::async_recursion as boxed;
use russh::client::{self, AuthResult, Handle, KeyboardInteractiveAuthResponse};
use russh::keys::agent::AgentIdentity;
use russh::keys::agent::client::{AgentClient, AgentStream};
use russh::keys::{HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate, load_secret_key};
use serde::Serialize;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

/// A host key, identified the way `ssh-keygen -lf` prints it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostKey {
    pub host: String,
    pub port: u16,
    pub algorithm: String,
    pub fingerprint: String,
    /// Set when a different key was trusted before.
    pub previous: Option<String>,
}

pub enum Opened {
    Ready(Tunnel),
    /// The key is new or has changed. Nothing was sent; the user has to decide.
    Untrusted(HostKey),
}

pub struct Tunnel {
    pub endpoint: Endpoint,
    session: Arc<Handle<Check>>,
    task: JoinHandle<()>,
}

impl Tunnel {
    pub fn is_closed(&self) -> bool {
        self.session.is_closed()
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub struct Check {
    trusted: Option<String>,
    seen: Arc<Mutex<Option<(String, String)>>>,
}

impl client::Handler for Check {
    type Error = russh::Error;
    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        let key = match key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
            PublicKeyOrCertificate::Certificate(c) => c.public_key().clone().into(),
        };
        let print = key.fingerprint(HashAlg::Sha256).to_string();
        let ok = self.trusted.as_deref() == Some(print.as_str());
        if let Ok(mut seen) = self.seen.lock() {
            *seen = Some((key.algorithm().to_string(), print));
        }
        Ok(ok)
    }
}

#[derive(Default)]
pub struct Secrets<'a> {
    pub password: Option<&'a str>,
    pub passphrase: Option<&'a str>,
}

fn failed(message: impl Into<String>) -> AppError {
    AppError::new(ErrorKind::Tunnel, message)
}

#[boxed]
pub async fn open(
    target: &Target,
    secrets: Secrets<'async_recursion>,
    trusted: Option<String>,
) -> Result<Opened> {
    let ssh = &target.ssh;
    let seen = Arc::new(Mutex::new(None));
    let mut config = client::Config::default();
    config.nodelay = true;
    config.keepalive_interval = Some(Duration::from_secs(30));
    let config = Arc::new(config);
    let check = Check {
        trusted: trusted.clone(),
        seen: seen.clone(),
    };
    let connect = client::connect(config, (ssh.host.as_str(), ssh.port), check);
    let mut session = match tokio::time::timeout(Duration::from_secs(15), connect).await {
        Err(_) => {
            return Err(failed(format!(
                "The SSH server {}:{} did not answer in time.",
                ssh.host, ssh.port
            ))
            .hint("Check the SSH host and port, and any VPN or firewall."));
        }
        Ok(Ok(s)) => s,
        Ok(Err(e)) => {
            let key = seen.lock().ok().and_then(|s| s.clone());
            return match key {
                Some((algorithm, fingerprint)) if Some(&fingerprint) != trusted.as_ref() => {
                    Ok(Opened::Untrusted(HostKey {
                        host: ssh.host.clone(),
                        port: ssh.port,
                        algorithm,
                        fingerprint,
                        previous: trusted,
                    }))
                }
                _ => Err(failed(format!(
                    "Could not connect to the SSH server {}:{}.",
                    ssh.host, ssh.port
                ))
                .hint("Check the SSH host and port, and that the server is running.")
                .detail(e)),
            };
        }
    };
    let auth = tokio::time::timeout(
        Duration::from_secs(30),
        authenticate(&mut session, target, secrets),
    );
    let ok = auth
        .await
        .map_err(|_| failed("The SSH server took too long to sign you in."))??;
    if !ok {
        return Err(
            failed("The SSH server rejected the sign-in.").hint(match ssh.auth {
                SshAuth::Password => "Check the SSH user name and password.",
                SshAuth::Key => {
                    "Check the SSH user name and that this key is authorised on the server."
                }
                SshAuth::Agent => "Check the SSH user name and that the agent holds the right key.",
            }),
        );
    }
    let session = Arc::new(session);
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let port = listener.local_addr()?.port();
    let (host, dest_port) = (target.host.clone(), target.port);
    let ssh_session = session.clone();
    let task = tokio::spawn(async move {
        while let Ok((mut socket, from)) = listener.accept().await {
            let (session, host) = (ssh_session.clone(), host.clone());
            tokio::spawn(async move {
                let _ = socket.set_nodelay(true);
                let opened = session
                    .channel_open_direct_tcpip(
                        host,
                        dest_port.into(),
                        "127.0.0.1",
                        from.port().into(),
                    )
                    .await;
                match opened {
                    Ok(channel) => {
                        let mut stream = channel.into_stream();
                        let _ = tokio::io::copy_bidirectional(&mut socket, &mut stream).await;
                    }
                    Err(e) => tracing::warn!("the SSH server refused to forward: {e}"),
                }
            });
        }
    });
    Ok(Opened::Ready(Tunnel {
        endpoint: Endpoint {
            host: "127.0.0.1".into(),
            port,
            tunnelled: true,
        },
        session,
        task,
    }))
}

async fn authenticate(
    s: &mut Handle<Check>,
    target: &Target,
    secrets: Secrets<'_>,
) -> Result<bool> {
    let ssh = &target.ssh;
    let user = ssh.user.clone();
    let broken = |e: russh::Error| failed("The SSH connection dropped while signing in.").detail(e);
    match ssh.auth {
        SshAuth::Password => {
            let password = secrets.password.unwrap_or_default().to_string();
            let r = s
                .authenticate_password(user.clone(), password.clone())
                .await
                .map_err(broken)?;
            if r.success() {
                return Ok(true);
            }
            // Many servers accept passwords only through keyboard-interactive.
            let mut r = s
                .authenticate_keyboard_interactive_start(user, None::<String>)
                .await
                .map_err(broken)?;
            for _ in 0..4 {
                match r {
                    KeyboardInteractiveAuthResponse::Success => return Ok(true),
                    KeyboardInteractiveAuthResponse::Failure { .. } => return Ok(false),
                    KeyboardInteractiveAuthResponse::InfoRequest { ref prompts, .. } => {
                        let answers = prompts.iter().map(|_| password.clone()).collect();
                        r = s
                            .authenticate_keyboard_interactive_respond(answers)
                            .await
                            .map_err(broken)?;
                    }
                }
            }
            Ok(false)
        }
        SshAuth::Key => {
            let pass = secrets.passphrase.filter(|p| !p.is_empty());
            let key = load_secret_key(&ssh.key_path, pass).map_err(|e| {
                let text = e.to_string().to_lowercase();
                if text.contains("encrypted")
                    || text.contains("crypt")
                    || text.contains("passphrase")
                {
                    failed("The SSH key could not be unlocked.")
                        .hint("Check the key's passphrase in the connection settings.")
                } else {
                    failed("The SSH key file could not be read.")
                        .hint("Choose an OpenSSH or PEM private key, not the .pub file.")
                }
                .detail(e)
            })?;
            let hash = s.best_supported_rsa_hash().await.map_err(broken)?.flatten();
            let key = PrivateKeyWithHashAlg::new(Arc::new(key), hash);
            Ok(s.authenticate_publickey(user, key)
                .await
                .map_err(broken)?
                .success())
        }
        SshAuth::Agent => agent(s, user).await,
    }
}

type Agent = AgentClient<Box<dyn AgentStream + Send + Unpin + 'static>>;

#[cfg(windows)]
async fn find_agent() -> Result<Agent> {
    Ok(
        match AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent").await {
            Ok(a) => a.dynamic(),
            Err(first) => match AgentClient::connect_pageant().await {
                Ok(a) => a.dynamic(),
                Err(_) => {
                    return Err(failed("No SSH agent is running.")
                    .hint("Start the OpenSSH Authentication Agent service or Pageant, or use a key file.")
                    .detail(first));
                }
            },
        },
    )
}

#[cfg(unix)]
async fn find_agent() -> Result<Agent> {
    Ok(AgentClient::connect_env()
        .await
        .map_err(|e| {
            failed("No SSH agent is running.")
                .hint("Start ssh-agent, so that SSH_AUTH_SOCK is set, or use a key file.")
                .detail(e)
        })?
        .dynamic())
}

async fn agent(s: &mut Handle<Check>, user: String) -> Result<bool> {
    let mut agent = find_agent().await?;
    let ids = agent
        .request_identities()
        .await
        .map_err(|e| failed("The SSH agent did not list its keys.").detail(e))?;
    if ids.is_empty() {
        return Err(failed("The SSH agent has no keys loaded.")
            .hint("Run ssh-add with your key, then try again."));
    }
    let hash = s
        .best_supported_rsa_hash()
        .await
        .map_err(|e| failed("The SSH connection dropped while signing in.").detail(e))?
        .flatten();
    for id in ids {
        let AgentIdentity::PublicKey { key, .. } = id else {
            continue;
        };
        let hash = key.algorithm().is_rsa().then_some(hash).flatten();
        if let Ok(AuthResult::Success) = s
            .authenticate_publickey_with(user.clone(), key, hash, &mut agent)
            .await
        {
            return Ok(true);
        }
    }
    Ok(false)
}
