// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Everything the app does, without any Tauri types, so it can be driven from tests.
pub mod ai;
pub mod files;
pub mod guard;
pub mod live;
pub mod run;
pub mod sample;
pub mod transfer;
pub mod vault;

use crate::db::Db;
use crate::error::Result;
use live::Live;
use run::ResultSet;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

pub struct App {
    pub db: Db,
    pub dir: PathBuf,
    pub vault: vault::Vault,
    pub files: files::Approved,
    live: Mutex<HashMap<String, Arc<Live>>>,
    results: Mutex<HashMap<String, Arc<ResultSet>>>,
    jobs: Mutex<HashMap<String, Arc<Job>>>,
    waiting: Mutex<Option<guard::Waiting>>,
    undoing: Mutex<Option<guard::UndoPlan>>,
}

/// A long import or export that can be cancelled.
#[derive(Default)]
pub struct Job {
    pub cancelled: AtomicBool,
    pub canceller: Mutex<Option<Arc<dyn crate::drivers::Canceller>>>,
}

impl Job {
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
    pub fn watch(&self, c: Arc<dyn crate::drivers::Canceller>) {
        *lock(&self.canceller) = Some(c);
    }
}

/// These maps hold plain values, so a panicked holder cannot leave them inconsistent.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

impl App {
    pub fn open(dir: PathBuf, vault_service: &str) -> Result<Self> {
        Ok(Self {
            db: Db::open(&dir)?,
            dir,
            vault: vault::Vault::new(vault_service),
            files: files::Approved::default(),
            live: Mutex::default(),
            results: Mutex::default(),
            jobs: Mutex::default(),
            waiting: Mutex::default(),
            undoing: Mutex::default(),
        })
    }

    pub fn start_job(&self, id: &str) -> Arc<Job> {
        let job = Arc::new(Job::default());
        lock(&self.jobs).insert(id.to_string(), job.clone());
        job
    }
    pub fn end_job(&self, id: &str) {
        lock(&self.jobs).remove(id);
    }
    pub async fn cancel_job(&self, id: &str) {
        let job = lock(&self.jobs).get(id).cloned();
        if let Some(job) = job {
            job.cancelled.store(true, Ordering::Relaxed);
            let c = lock(&job.canceller).clone();
            if let Some(c) = c {
                c.cancel().await;
            }
        }
    }
}
