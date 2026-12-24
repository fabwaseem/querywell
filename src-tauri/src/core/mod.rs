// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Pure logic. Nothing in here knows about Tauri or a live database.
pub mod changes;
pub mod csv;
pub mod dialect;
pub mod explain;
pub mod export;
pub mod import;
pub mod literal;
pub mod number;
pub mod sql;
pub mod store;
pub mod undo;
pub mod value;
pub mod view;
