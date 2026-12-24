// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

use super::{S, blocking};
use crate::core::import::CsvOptions;
use crate::error::{AppError, Result};
use crate::service::transfer::{Done, ExportOptions, ImportPlan, ImportPreview, Progress, Source};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder};

/// In debug builds a test can name the next file by writing its path into the file that
/// `QUERYWELL_TEST_PICK` points to, because a script cannot use a file dialog.
fn test_pick() -> Option<PathBuf> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let text = std::fs::read_to_string(std::env::var_os("QUERYWELL_TEST_PICK")?).ok()?;
    Some(PathBuf::from(text.trim()))
}

fn filters(kind: &str) -> &'static [(&'static str, &'static [&'static str])] {
    match kind {
        "sqlite" => &[
            (
                "SQLite databases",
                &["db", "sqlite", "sqlite3", "db3", "s3db"],
            ),
            ("All files", &["*"]),
        ],
        "certificate" => &[
            ("Certificates", &["pem", "crt", "cer"]),
            ("All files", &["*"]),
        ],
        "csv" => &[
            ("CSV and text", &["csv", "tsv", "txt"]),
            ("All files", &["*"]),
        ],
        "tsv" => &[("Tab-separated text", &["tsv"])],
        "json" => &[("JSON", &["json", "jsonl", "ndjson"])],
        "sql" => &[("SQL", &["sql"])],
        "markdown" => &[("Markdown", &["md"])],
        "import" => &[(
            "CSV, JSON and SQL",
            &["csv", "tsv", "txt", "json", "jsonl", "ndjson", "sql"],
        )],
        _ => &[("All files", &["*"])],
    }
}

async fn choose(
    app: &S<'_>,
    handle: &AppHandle,
    kind: String,
    name: Option<String>,
) -> Result<Option<String>> {
    let picked = match test_pick() {
        Some(p) => Some(p),
        None => {
            let mut d: FileDialogBuilder<_> = handle.dialog().file();
            if let Some(w) = handle.get_webview_window("main") {
                d = d.set_parent(&w);
            }
            for (label, ext) in filters(&kind) {
                d = d.add_filter(*label, ext);
            }
            let (tx, rx) = tokio::sync::oneshot::channel();
            let done = move |p| {
                let _ = tx.send(p);
            };
            match name {
                Some(n) => d.set_file_name(n).save_file(done),
                None => d.pick_file(done),
            }
            let chosen = rx.await.map_err(|e| {
                AppError::internal("The file window closed unexpectedly.").detail(e)
            })?;
            chosen.and_then(|p| p.into_path().ok())
        }
    };
    if let Some(p) = &picked {
        app.files.add(p);
    }
    Ok(picked.map(|p| p.display().to_string()))
}

#[tauri::command]
pub async fn pick_open(app: S<'_>, handle: AppHandle, kind: String) -> Result<Option<String>> {
    choose(&app, &handle, kind, None).await
}

#[tauri::command]
pub async fn pick_save(
    app: S<'_>,
    handle: AppHandle,
    kind: String,
    name: String,
) -> Result<Option<String>> {
    choose(&app, &handle, kind, Some(name)).await
}

fn progress(channel: Channel<u64>) -> Progress {
    Arc::new(move |n| {
        let _ = channel.send(n);
    })
}

#[tauri::command]
pub async fn export_result(
    app: S<'_>,
    job: String,
    result: String,
    path: String,
    options: ExportOptions,
    events: Channel<u64>,
) -> Result<Done> {
    let j = app.start_job(&job);
    let out = blocking(&app, move |a| {
        a.export_result(&result, &path, &options, &j, &progress(events))
    })
    .await;
    app.end_job(&job);
    out
}

#[tauri::command]
pub async fn export_tables(
    app: S<'_>,
    job: String,
    connection: String,
    tables: Vec<(String, String)>,
    path: String,
    options: ExportOptions,
    events: Channel<u64>,
) -> Result<Done> {
    let j = app.start_job(&job);
    let out = app
        .export_tables(&connection, &tables, &path, &options, &j, &progress(events))
        .await;
    app.end_job(&job);
    out
}

#[derive(Serialize)]
pub struct Previewed {
    preview: ImportPreview,
    csv: CsvOptions,
}

#[tauri::command]
pub async fn import_preview(
    app: S<'_>,
    connection: String,
    path: String,
    source: Source,
    csv: Option<CsvOptions>,
) -> Result<Previewed> {
    let dialect = app.live(&connection)?.dialect();
    blocking(&app, move |a| {
        let (preview, csv) = a.import_preview(&path, source, csv, dialect)?;
        Ok(Previewed { preview, csv })
    })
    .await
}

#[tauri::command]
pub async fn import_rows(
    app: S<'_>,
    job: String,
    connection: String,
    path: String,
    plan: ImportPlan,
    events: Channel<u64>,
) -> Result<Done> {
    let j = app.start_job(&job);
    let out = app
        .import(&connection, &path, &plan, &j, &progress(events))
        .await;
    app.end_job(&job);
    out
}

#[tauri::command]
pub async fn import_sql(
    app: S<'_>,
    job: String,
    connection: String,
    path: String,
    confirmed: bool,
    events: Channel<u64>,
) -> Result<Done> {
    let j = app.start_job(&job);
    let out = app
        .import_sql(&connection, &path, confirmed, &j, &progress(events))
        .await;
    app.end_job(&job);
    out
}

#[tauri::command]
pub async fn cancel_job(app: S<'_>, job: String) -> Result<()> {
    app.cancel_job(&job).await;
    Ok(())
}

#[tauri::command]
pub async fn export_user_data(app: S<'_>, path: String) -> Result<()> {
    blocking(&app, move |a| a.export_user_data(&path)).await
}
