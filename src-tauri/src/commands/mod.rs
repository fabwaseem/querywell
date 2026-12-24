// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Thin bridges from the page to `service`. Nothing here makes decisions.
mod connections;
mod data;
mod files;
mod library;

use crate::error::{AppError, Result};
use crate::service::App;
use std::sync::Arc;
use tauri::State;
use tauri::ipc::Invoke;

pub type S<'a> = State<'a, Arc<App>>;

/// Runs work that reads disks or loops over many rows away from the async threads.
async fn blocking<T: Send + 'static>(
    app: &S<'_>,
    f: impl FnOnce(&App) -> Result<T> + Send + 'static,
) -> Result<T> {
    let app = app.inner().clone();
    tauri::async_runtime::spawn_blocking(move || f(&app))
        .await
        .map_err(|e| AppError::internal("Querywell hit an unexpected problem.").detail(e))?
}

pub fn handler() -> impl Fn(Invoke) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        library::bootstrap,
        library::set_setting,
        library::open_link,
        library::open_notices,
        library::open_data_folder,
        library::history,
        library::clear_history,
        library::saved,
        library::put_saved,
        library::delete_saved,
        library::ai_status,
        library::set_ai,
        library::ai_preview,
        library::ai_generate,
        connections::connections,
        connections::save_connection,
        connections::delete_connection,
        connections::test_connection,
        connections::connect,
        connections::disconnect,
        connections::trust_host,
        connections::create_sample,
        connections::catalog,
        connections::table_detail,
        data::statement_at,
        data::warnings,
        library::set_zoom,
        data::run_sql,
        data::preview_run,
        data::changes,
        data::forget_changes,
        data::undo_preview,
        data::undo_apply,
        data::save_undo,
        data::set_undo_days,
        data::cancel_run,
        data::close_tab,
        data::browse,
        data::rows,
        data::cell,
        data::set_view,
        data::format_rows,
        data::preview_changes,
        data::apply_changes,
        data::explain,
        files::pick_open,
        files::pick_save,
        files::export_result,
        files::export_tables,
        files::import_preview,
        files::import_rows,
        files::import_sql,
        files::cancel_job,
        files::export_user_data,
    ]
}
