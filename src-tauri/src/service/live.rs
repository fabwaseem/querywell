// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Open connections. Each editor tab gets its own server session, so transactions and
//! cancellation in one tab never affect another.
use super::vault::Secret;
use super::{App, lock, new_id};
use crate::core::dialect::Dialect;
use crate::core::undo::ChangeSet;
use crate::db::Profile;
use crate::drivers::catalog::{self, Catalog, Detail};
use crate::drivers::tunnel::{self, HostKey, Opened, Tunnel};
use crate::drivers::{self, Canceller, Driver, Endpoint};
use crate::error::{AppError, ErrorKind, Result};
use async_recursion::async_recursion as boxed;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{OwnedMappedMutexGuard, OwnedMutexGuard};

/// Secrets typed into the connection form. `None` means keep what is stored.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NewSecrets {
    pub password: Option<String>,
    pub ssh_password: Option<String>,
    pub ssh_passphrase: Option<String>,
}

#[derive(Default)]
struct Secrets {
    password: Option<Secret>,
    ssh_password: Option<Secret>,
    ssh_passphrase: Option<Secret>,
}

type Slot = Option<Box<dyn Driver>>;
type Meta = OwnedMappedMutexGuard<Slot, Box<dyn Driver>>;

pub struct Live {
    pub profile: Profile,
    secrets: Secrets,
    tunnel: tokio::sync::Mutex<Option<Tunnel>>,
    trusted: Mutex<Option<String>>,
    /// Used for browsing the schema and applying edits, never for the user's own SQL.
    meta: Arc<tokio::sync::Mutex<Slot>>,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    catalog: Mutex<Option<Arc<Catalog>>>,
}

#[derive(Default)]
pub struct Session {
    pub driver: tokio::sync::Mutex<Option<Box<dyn Driver>>>,
    pub running: Mutex<Option<Running>>,
    /// Held while a cancel request is in flight, so it cannot hit the next query.
    pub gate: tokio::sync::Mutex<()>,
    /// Cancel was asked for. It also stops statements of the same run that have not begun.
    pub stop: AtomicBool,
    pub in_transaction: AtomicBool,
}

#[derive(Clone)]
pub struct Running {
    /// Set as soon as the driver returns, before the gate is taken.
    pub done: Arc<AtomicBool>,
    pub cancelled: Arc<AtomicBool>,
    pub canceller: Arc<dyn Canceller>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum Connected {
    Ready { server: String },
    HostKey { key: HostKey },
}

impl Live {
    pub fn dialect(&self) -> Dialect {
        self.profile.engine
    }

    async fn endpoint(&self) -> Result<std::result::Result<Endpoint, HostKey>> {
        let t = &self.profile.target;
        if self.dialect() == Dialect::Sqlite || !t.ssh.enabled {
            return Ok(Ok(Endpoint {
                host: t.host.clone(),
                port: t.port,
                tunnelled: false,
            }));
        }
        let mut slot = self.tunnel.lock().await;
        if let Some(t) = slot.as_ref().filter(|t| !t.is_closed()) {
            return Ok(Ok(t.endpoint.clone()));
        }
        let secrets = tunnel::Secrets {
            password: self.secrets.ssh_password.as_ref().map(|s| s.as_str()),
            passphrase: self.secrets.ssh_passphrase.as_ref().map(|s| s.as_str()),
        };
        let trusted = lock(&self.trusted).clone();
        match tunnel::open(t, secrets, trusted).await? {
            Opened::Untrusted(key) => Ok(Err(key)),
            Opened::Ready(tunnel) => {
                let e = tunnel.endpoint.clone();
                *slot = Some(tunnel);
                Ok(Ok(e))
            }
        }
    }

    /// A new, separate server session.
    #[boxed]
    pub async fn open_driver(&self) -> Result<Box<dyn Driver>> {
        let endpoint = self.endpoint().await?.map_err(|_| {
            AppError::new(ErrorKind::Tunnel, "The SSH server's key changed.")
                .hint("Disconnect and connect again to review the new key.")
        })?;
        let password = self.secrets.password.as_ref().map(|s| s.as_str());
        let p = &self.profile;
        drivers::open(p.engine, &p.target, password, &endpoint, p.read_only).await
    }

    pub fn session(&self, tab: &str) -> Arc<Session> {
        lock(&self.sessions)
            .entry(tab.to_string())
            .or_default()
            .clone()
    }

    /// The browsing session, reconnected first if it dropped.
    #[boxed]
    async fn meta(&self) -> Result<Meta> {
        let mut slot = self.meta.clone().lock_owned().await;
        if slot.as_ref().is_none_or(|d| d.is_closed()) {
            *slot = Some(self.open_driver().await?);
        }
        OwnedMutexGuard::try_map(slot, Option::as_mut)
            .map_err(|_| AppError::internal("The connection is not open."))
    }

    /// Saves staged edits and reads the rows on both sides of the change.
    #[boxed]
    pub async fn save_edits(&self, plan: &super::run::EditPlan) -> Result<Option<ChangeSet>> {
        let cat = self.catalog(false).await?;
        let mut meta = self.meta().await?;
        super::guard::save_edits(
            &mut **meta,
            &cat,
            &plan.source,
            &plan.columns,
            &plan.touched,
            &plan.edits,
            &plan.statements,
        )
        .await
    }

    #[boxed]
    pub async fn catalog(&self, refresh: bool) -> Result<Arc<Catalog>> {
        let cached = lock(&self.catalog).clone();
        if let Some(c) = cached.filter(|_| !refresh) {
            return Ok(c);
        }
        let mut meta = self.meta().await?;
        let c = Arc::new(catalog::load(&mut **meta).await?);
        *lock(&self.catalog) = Some(c.clone());
        Ok(c)
    }

    #[boxed]
    pub async fn detail(&self, schema: &str, table: &str) -> Result<Detail> {
        let c = self.catalog(false).await?;
        let mut meta = self.meta().await?;
        catalog::detail(&mut **meta, &c, schema, table).await
    }
}

impl App {
    fn stored_secrets(&self, p: &Profile, new: &NewSecrets) -> Result<Secrets> {
        let id = &p.id;
        let pick = |typed: &Option<String>, name: &str| -> Result<Option<Secret>> {
            match typed {
                Some(t) if t.is_empty() => Ok(None),
                Some(t) => Ok(Some(Secret::new(t.clone()))),
                None if id.is_empty() => Ok(None),
                None => self.vault.get(&format!("{id}:{name}")),
            }
        };
        let password = pick(&new.password, "password")?;
        // A miss takes a moment to confirm, so the SSH entries are only read for a tunnel.
        if !p.target.ssh.enabled {
            return Ok(Secrets {
                password,
                ..Default::default()
            });
        }
        Ok(Secrets {
            password,
            ssh_password: pick(&new.ssh_password, "ssh-password")?,
            ssh_passphrase: pick(&new.ssh_passphrase, "ssh-passphrase")?,
        })
    }

    fn build(&self, profile: Profile, new: &NewSecrets) -> Result<Live> {
        let t = &profile.target;
        if profile.engine != Dialect::Sqlite {
            if t.host.trim().is_empty() || t.port == 0 {
                return Err(AppError::input("Enter the server's host and port."));
            }
            if t.ssh.enabled
                && (t.ssh.host.trim().is_empty() || t.ssh.port == 0 || t.ssh.user.trim().is_empty())
            {
                return Err(AppError::input("Enter the SSH host, port and user name."));
            }
        }
        let trusted = if t.ssh.enabled {
            self.db.host_key(&t.ssh.host, t.ssh.port)?
        } else {
            None
        };
        // SQLite has no secrets, so the vault is never touched for it.
        let secrets = if profile.engine == Dialect::Sqlite {
            Secrets::default()
        } else {
            self.stored_secrets(&profile, new)?
        };
        Ok(Live {
            secrets,
            profile,
            tunnel: Default::default(),
            trusted: Mutex::new(trusted),
            meta: Default::default(),
            sessions: Mutex::default(),
            catalog: Mutex::default(),
        })
    }

    #[boxed]
    async fn start(live: &Live) -> Result<Connected> {
        if let Err(key) = live.endpoint().await? {
            return Ok(Connected::HostKey { key });
        }
        let server = match live.meta().await {
            Ok(m) => m.server(),
            Err(e) if e.kind == ErrorKind::Auth && live.secrets.password.is_none() => {
                return Err(AppError {
                    message: "The server wants a password, and none is saved for this connection."
                        .into(),
                    hint: Some("Edit the connection and enter it.".into()),
                    ..e
                });
            }
            Err(e) => return Err(e),
        };
        Ok(Connected::Ready { server })
    }

    #[boxed]
    pub async fn connect(&self, id: &str) -> Result<Connected> {
        let existing = lock(&self.live).get(id).cloned();
        if let Some(l) = existing {
            return Self::start(&l).await;
        }
        let live = self.build(self.db.profile(id)?, &NewSecrets::default())?;
        let r = Self::start(&live).await?;
        if matches!(r, Connected::Ready { .. }) {
            lock(&self.live).insert(id.to_string(), Arc::new(live));
        }
        Ok(r)
    }

    /// Tries settings from the form without saving anything.
    #[boxed]
    pub async fn test(&self, profile: Profile, secrets: NewSecrets) -> Result<Connected> {
        let live = self.build(profile, &secrets)?;
        Self::start(&live).await
    }

    pub fn disconnect(&self, id: &str) {
        lock(&self.live).remove(id);
        self.drop_results(|r| r.connection == id);
    }

    pub fn live(&self, id: &str) -> Result<Arc<Live>> {
        lock(&self.live).get(id).cloned().ok_or_else(|| {
            AppError::new(ErrorKind::Connect, "This connection is closed.")
                .hint("Connect again from the list.")
        })
    }

    pub fn save_connection(&self, mut p: Profile, secrets: NewSecrets) -> Result<Profile> {
        if p.name.trim().is_empty() {
            return Err(AppError::input("Give the connection a name."));
        }
        if p.id.is_empty() {
            p.id = new_id();
        }
        self.db.save_profile(&p)?;
        for (name, v) in [
            ("password", &secrets.password),
            ("ssh-password", &secrets.ssh_password),
            ("ssh-passphrase", &secrets.ssh_passphrase),
        ] {
            if let Some(v) = v {
                self.vault.set(&format!("{}:{name}", p.id), v)?;
            }
        }
        self.disconnect(&p.id);
        Ok(p)
    }

    pub fn delete_connection(&self, id: &str) -> Result<()> {
        self.disconnect(id);
        if self.db.profile(id)?.engine != Dialect::Sqlite {
            for name in ["password", "ssh-password", "ssh-passphrase"] {
                self.vault.remove(&format!("{id}:{name}"))?;
            }
        }
        self.db.delete_profile(id)
    }

    pub async fn close_tab(&self, tab: &str) {
        self.cancel(tab).await;
        for l in lock(&self.live).values() {
            lock(&l.sessions).remove(tab);
        }
        self.drop_results(|r| r.tab == tab);
    }

    pub async fn cancel(&self, tab: &str) {
        let sessions: Vec<_> = lock(&self.live)
            .values()
            .filter_map(|l| lock(&l.sessions).get(tab).cloned())
            .collect();
        for s in sessions {
            s.stop.store(true, Ordering::Relaxed);
            let _gate = s.gate.lock().await;
            let running = lock(&s.running).clone();
            if let Some(r) = running {
                r.cancelled.store(true, Ordering::Relaxed);
                // A server ignores a cancel that arrives just before the statement begins, so
                // ask again until it has stopped. The gate keeps this away from the next one.
                for pause in [50u64, 100, 200, 400, 800, 1600, 3200] {
                    r.canceller.cancel().await;
                    let until = Instant::now() + Duration::from_millis(pause);
                    while Instant::now() < until && !r.done.load(Ordering::Relaxed) {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                    if r.done.load(Ordering::Relaxed) {
                        break;
                    }
                }
            }
        }
    }
}
