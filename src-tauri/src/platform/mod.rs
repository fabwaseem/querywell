// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Code that depends on the operating system, behind two traits. Only the Windows part has
//! been used by a person; the other one has only had its encryption tested.
use crate::error::Result;

#[cfg(any(not(windows), test))]
mod other;
#[cfg(windows)]
mod windows;

#[cfg(not(windows))]
pub use other::Other as Platform;
#[cfg(windows)]
pub use windows::Windows as Platform;

/// What the custom title bar needs from the system.
pub trait WindowChrome {
    /// Connects the drawn maximise button to the system's own window features.
    fn attach(window: &tauri::WebviewWindow);
}

/// Encrypts blocks of data so that only this person's account can read them.
pub trait Sealed {
    /// False when there is no place for the key, such as Linux without a keyring.
    fn ready() -> bool {
        true
    }
    fn seal(plain: &[u8]) -> Result<Vec<u8>>;
    fn unseal(sealed: &[u8]) -> Result<Vec<u8>>;
}

/// The system's name in messages.
pub const SYSTEM: &str = if cfg!(windows) {
    "Windows"
} else if cfg!(target_os = "macos") {
    "macOS"
} else {
    "The system"
};
/// Where passwords are kept.
pub const VAULT: &str = if cfg!(windows) {
    "Windows Credential Manager"
} else if cfg!(target_os = "macos") {
    "The macOS Keychain"
} else {
    "The system keyring"
};

#[cfg(test)]
mod tests {
    use super::*;

    /// On Windows this also tries the code for the other systems.
    #[test]
    fn sealed_rows_come_back_and_are_unreadable() {
        works::<Platform>();
        works::<other::Other>();
        other::forget_test_key();
    }

    fn works<P: Sealed>() {
        assert!(P::ready());
        let plain = b"the old value of a row".repeat(200);
        let sealed = P::seal(&plain).unwrap();
        assert!(!sealed.windows(9).any(|w| w == b"old value"));
        assert_eq!(P::unseal(&sealed).unwrap(), plain);
        let mut changed = sealed.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(P::unseal(&changed).is_err());
        assert!(P::unseal(&[1, 2, 3]).is_err());
    }
}
