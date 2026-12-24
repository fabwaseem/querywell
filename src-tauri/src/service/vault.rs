// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Secrets live in the system's own keychain and nowhere else: Credential Manager on Windows,
//! the Keychain on macOS, and the Secret Service (GNOME Keyring, KWallet) on Linux.
use crate::error::{AppError, ErrorKind, Result};
use crate::platform::{SYSTEM, VAULT};
use keyring::{Entry, Error};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use zeroize::Zeroizing;

/// Windows Credential Manager sometimes answers "not found" for an entry that exists while other
/// calls are running, in this app or another. So calls take turns, and a miss is checked again.
static TURN: Mutex<()> = Mutex::new(());
fn turn() -> MutexGuard<'static, ()> {
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}
const CHECKS: [u64; 4] = [0, 10, 30, 60];

pub struct Vault {
    service: String,
}

pub type Secret = Zeroizing<String>;

fn failed(e: Error) -> AppError {
    AppError::new(ErrorKind::Vault, format!("{VAULT} could not be used."))
        .hint(if cfg!(any(windows, target_os = "macos")) {
            "Check that your account can save passwords there, then try again."
        } else {
            "Install and unlock GNOME Keyring or KWallet, then try again."
        })
        .detail(e)
}

impl Vault {
    pub fn new(service: &str) -> Self {
        Self {
            service: service.to_string(),
        }
    }
    fn entry(&self, name: &str) -> Result<Entry> {
        Entry::new(&self.service, name).map_err(failed)
    }
    pub fn get(&self, name: &str) -> Result<Option<Secret>> {
        let _turn = turn();
        self.read(name)
    }
    fn read(&self, name: &str) -> Result<Option<Secret>> {
        for pause in CHECKS {
            std::thread::sleep(Duration::from_millis(pause));
            match self.entry(name)?.get_password() {
                Ok(p) => return Ok(Some(Zeroizing::new(p))),
                Err(Error::NoEntry) => {}
                Err(e) => return Err(failed(e)),
            }
        }
        Ok(None)
    }
    /// An empty secret removes the entry.
    pub fn set(&self, name: &str, secret: &str) -> Result<()> {
        if secret.is_empty() {
            return self.remove(name);
        }
        let _turn = turn();
        self.entry(name)?.set_password(secret).map_err(failed)?;
        // Say so now, not at the next connection, if the system did not keep it.
        if self.read(name)?.is_none_or(|s| s.as_str() != secret) {
            return Err(AppError::new(
                ErrorKind::Vault,
                format!("{SYSTEM} did not keep the password."),
            )
            .hint("Save the connection again."));
        }
        Ok(())
    }
    pub fn remove(&self, name: &str) -> Result<()> {
        let _turn = turn();
        match self.entry(name)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(e) => Err(failed(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_secret_can_be_read_back_under_load() {
        let threads: Vec<_> = (0..8)
            .map(|t| {
                std::thread::spawn(move || {
                    let v = Vault::new("Querywell (tests)");
                    let mut lost = 0;
                    for i in 0..20 {
                        let name = format!("load-{t}-{i}");
                        v.set(&name, "s3cret").unwrap();
                        let got = v.get(&name).unwrap();
                        lost += usize::from(got.as_ref().map(|s| s.as_str()) != Some("s3cret"));
                        v.remove(&name).unwrap();
                    }
                    lost
                })
            })
            .collect();
        let lost: usize = threads.into_iter().map(|t| t.join().unwrap()).sum();
        assert_eq!(lost, 0, "{lost} secrets were lost");
    }
}
