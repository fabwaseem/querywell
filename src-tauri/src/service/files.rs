// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! The web page may only name files that the user picked in a file dialog.
use super::lock;
use crate::error::{AppError, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Default)]
pub struct Approved(Mutex<HashSet<PathBuf>>);

impl Approved {
    pub fn add(&self, path: &Path) {
        lock(&self.0).insert(path.to_path_buf());
    }
    pub fn check(&self, path: &str) -> Result<PathBuf> {
        let p = PathBuf::from(path);
        if lock(&self.0).contains(&p) {
            Ok(p)
        } else {
            Err(
                AppError::input("Querywell has not been given access to that file.")
                    .hint("Choose the file again with the file picker."),
            )
        }
    }
}
