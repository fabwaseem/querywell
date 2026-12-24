// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Linux and macOS. The system has no call that encrypts for one account, so the key for
//! kept rows is made here once and stays in the system's own keychain.
use super::{Sealed, WindowChrome};
use crate::error::{AppError, Result};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use std::sync::Mutex;

pub struct Other;

/// Bound to every sealed block, so that a block cannot pass for anything else.
const USE: &[u8] = b"querywell kept rows v1";
static KEY: Mutex<Option<[u8; 32]>> = Mutex::new(None);

fn failed(e: impl std::fmt::Display) -> AppError {
    AppError::internal("The kept rows could not be protected.").detail(e)
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut out = [0; N];
    SystemRandom::new().fill(&mut out).map_err(failed)?;
    Ok(out)
}

fn entry() -> Result<keyring::Entry> {
    let service = if cfg!(test) {
        "Querywell (tests)"
    } else {
        "Querywell"
    };
    keyring::Entry::new(service, "kept-rows-key").map_err(failed)
}

#[cfg(test)]
pub fn forget_test_key() {
    entry().unwrap().delete_credential().unwrap();
}

fn key() -> Result<LessSafeKey> {
    let mut held = KEY.lock().unwrap_or_else(|e| e.into_inner());
    let bytes = match *held {
        Some(k) => k,
        None => {
            let entry = entry()?;
            let k = match entry.get_secret() {
                Ok(k) => k
                    .try_into()
                    .map_err(|_| failed("the stored key is damaged"))?,
                Err(keyring::Error::NoEntry) => {
                    let k = random()?;
                    entry.set_secret(&k).map_err(failed)?;
                    k
                }
                Err(e) => return Err(failed(e)),
            };
            *held = Some(k);
            k
        }
    };
    Ok(LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, &bytes).map_err(failed)?,
    ))
}

impl Sealed for Other {
    fn ready() -> bool {
        key().is_ok()
    }
    fn seal(plain: &[u8]) -> Result<Vec<u8>> {
        let nonce: [u8; NONCE_LEN] = random()?;
        let mut body = plain.to_vec();
        key()?
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(USE),
                &mut body,
            )
            .map_err(failed)?;
        Ok([nonce.as_slice(), &body].concat())
    }
    fn unseal(sealed: &[u8]) -> Result<Vec<u8>> {
        let (nonce, body) = sealed
            .split_at_checked(NONCE_LEN)
            .ok_or_else(|| failed("the block is too short"))?;
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(failed)?;
        let mut body = body.to_vec();
        let plain = key()?
            .open_in_place(nonce, Aad::from(USE), &mut body)
            .map_err(failed)?;
        Ok(plain.to_vec())
    }
}

impl WindowChrome for Other {
    /// macOS draws its own buttons, and on Linux the page's buttons are enough.
    fn attach(_: &tauri::WebviewWindow) {}
}
