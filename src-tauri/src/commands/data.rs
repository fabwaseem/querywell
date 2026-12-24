// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

use super::{S, blocking};
use crate::core::changes::Edit;
use crate::core::dialect::Dialect;
use crate::core::explain::Plan;
use crate::core::export::Format;
use crate::core::sql;
use crate::core::view::{Filter, Sort};
use crate::db::Change;
use crate::error::Result;
use crate::service::guard::{Preview, UndoPreview, Undone};
use crate::service::run::{
    Applied, Browse, Browsed, Emit, FullCell, RunEvent, RunOptions, RunSummary, Warning, WireCell,
};
use std::sync::Arc;
use tauri::ipc::Channel;

fn emit(channel: Channel<RunEvent>) -> Emit {
    Arc::new(move |e| {
        // The page is gone if this fails, so there is nobody to tell.
        let _ = channel.send(e);
    })
}

/// Finds the statement around the cursor. Positions count UTF-16 units, as the editor does.
#[tauri::command]
pub async fn statement_at(
    text: String,
    cursor: usize,
    dialect: Dialect,
) -> Result<Option<(u32, u32)>> {
    let at = sql::from_utf16(&text, cursor);
    Ok(sql::at_cursor(&text, dialect, at)
        .map(|r| (sql::utf16(&text, r.start), sql::utf16(&text, r.end))))
}

#[tauri::command]
pub async fn warnings(app: S<'_>, connection: String, text: String) -> Result<Vec<Warning>> {
    app.warnings(&connection, &text)
}

#[tauri::command]
pub async fn run_sql(
    app: S<'_>,
    connection: String,
    tab: String,
    text: String,
    options: RunOptions,
    events: Channel<RunEvent>,
) -> Result<RunSummary> {
    app.run(&connection, &tab, &text, options, emit(events))
        .await
}

/// Shows what one `UPDATE` or `DELETE` would do, without keeping it.
#[tauri::command]
pub async fn preview_run(
    app: S<'_>,
    connection: String,
    tab: String,
    text: String,
) -> Result<Option<Preview>> {
    app.preview_run(&connection, &tab, &text).await
}

#[tauri::command]
pub async fn changes(app: S<'_>) -> Result<Vec<Change>> {
    blocking(&app, |a| a.db.changes(None)).await
}

#[tauri::command]
pub async fn forget_changes(app: S<'_>, id: Option<i64>) -> Result<()> {
    blocking(&app, move |a| a.db.forget_changes(id, i64::MAX)).await
}

#[tauri::command]
pub async fn undo_preview(app: S<'_>, id: i64) -> Result<UndoPreview> {
    app.undo_preview(id).await
}

#[tauri::command]
pub async fn save_undo(app: S<'_>, plan: String, path: String) -> Result<()> {
    blocking(&app, move |a| a.save_undo(&plan, &path)).await
}

#[tauri::command]
pub async fn undo_apply(app: S<'_>, plan: String) -> Result<Undone> {
    app.undo_apply(&plan).await
}

#[tauri::command]
pub async fn set_undo_days(app: S<'_>, days: i64) -> Result<()> {
    blocking(&app, move |a| a.set_undo_days(days)).await
}

#[tauri::command]
pub async fn cancel_run(app: S<'_>, tab: String) -> Result<()> {
    app.cancel(&tab).await;
    Ok(())
}

#[tauri::command]
pub async fn close_tab(app: S<'_>, tab: String) -> Result<()> {
    app.close_tab(&tab).await;
    Ok(())
}

#[tauri::command]
pub async fn browse(
    app: S<'_>,
    connection: String,
    tab: String,
    query: Browse,
    limit: usize,
    events: Channel<RunEvent>,
) -> Result<Browsed> {
    app.browse(&connection, &tab, query, limit, emit(events))
        .await
}

#[tauri::command]
pub async fn rows(
    app: S<'_>,
    result: String,
    start: usize,
    count: usize,
) -> Result<Vec<Vec<WireCell>>> {
    blocking(&app, move |a| a.rows(&result, start, count)).await
}

#[tauri::command]
pub async fn cell(app: S<'_>, result: String, row: usize, column: usize) -> Result<FullCell> {
    blocking(&app, move |a| a.cell(&result, row, column)).await
}

#[tauri::command]
pub async fn set_view(
    app: S<'_>,
    result: String,
    filters: Vec<Filter>,
    sort: Option<Sort>,
) -> Result<usize> {
    blocking(&app, move |a| a.set_view(&result, &filters, sort)).await
}

#[tauri::command]
pub async fn format_rows(
    app: S<'_>,
    result: String,
    ranges: Vec<(usize, usize)>,
    columns: Vec<usize>,
    format: Format,
    header: bool,
) -> Result<String> {
    blocking(&app, move |a| {
        a.format_rows(&result, &ranges, &columns, format, header)
    })
    .await
}

#[tauri::command]
pub async fn preview_changes(
    app: S<'_>,
    result: String,
    edits: Vec<Edit>,
) -> Result<(String, Vec<String>)> {
    blocking(&app, move |a| a.preview_changes(&result, edits)).await
}

#[tauri::command]
pub async fn apply_changes(app: S<'_>, result: String, plan: String) -> Result<Applied> {
    app.apply_changes(&result, &plan).await
}

#[tauri::command]
pub async fn explain(app: S<'_>, connection: String, text: String, analyze: bool) -> Result<Plan> {
    app.explain(&connection, &text, analyze).await
}
