// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

use super::{S, blocking};
use crate::db::{HistoryItem, Profile, Saved, now};
use crate::error::{AppError, Result};
use crate::platform::SYSTEM;
use crate::service::ai::{AiSettings, AiStatus};
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    version: String,
    data_dir: String,
    connections: Vec<Profile>,
    ui: Option<String>,
    workspace: Option<String>,
    undo_days: i64,
}

#[tauri::command]
pub async fn bootstrap(app: S<'_>, handle: AppHandle) -> Result<Bootstrap> {
    let version = handle.package_info().version.to_string();
    blocking(&app, move |a| {
        a.forget_old_changes()?;
        Ok(Bootstrap {
            version,
            data_dir: a.dir.display().to_string(),
            connections: a.db.profiles()?,
            ui: a.db.setting("ui")?,
            workspace: a.db.setting("workspace")?,
            undo_days: a.undo_days(),
        })
    })
    .await
}

/// The page may store only its own two documents.
#[tauri::command]
pub async fn set_setting(app: S<'_>, key: String, value: String) -> Result<()> {
    if !matches!(key.as_str(), "ui" | "workspace") {
        return Err(AppError::input("That setting does not exist."));
    }
    blocking(&app, move |a| a.db.set_setting(&key, Some(&value))).await
}

fn opened(r: std::result::Result<(), tauri_plugin_opener::Error>) -> Result<()> {
    r.map_err(|e| AppError::internal(format!("{SYSTEM} could not open that.")).detail(e))
}

/// The page names a link and never gives an address.
#[tauri::command]
pub async fn open_link(handle: AppHandle, name: String) -> Result<()> {
    let url = match name.as_str() {
        "author" => "https://fabwaseem.com/",
        "source" => "https://github.com/fabwaseem/querywell",
        _ => return Err(AppError::input("That link does not exist.")),
    };
    opened(handle.opener().open_url(url, None::<&str>))
}

#[tauri::command]
pub async fn open_notices(handle: AppHandle) -> Result<()> {
    let path = handle
        .path()
        .resolve("THIRD-PARTY.txt", tauri::path::BaseDirectory::Resource)
        .map_err(|e| AppError::internal("The licence list is missing.").detail(e))?;
    opened(handle.opener().open_path(
        path.to_string_lossy().trim_start_matches(r"\\?\"),
        None::<&str>,
    ))
}

#[tauri::command]
pub async fn open_data_folder(app: S<'_>, handle: AppHandle) -> Result<()> {
    opened(handle.opener().reveal_item_in_dir(&app.db.path))
}

#[tauri::command]
pub async fn history(app: S<'_>, search: String, before: Option<i64>) -> Result<Vec<HistoryItem>> {
    blocking(&app, move |a| a.db.history(&search, before, 100)).await
}

#[tauri::command]
pub async fn clear_history(app: S<'_>, id: Option<i64>) -> Result<()> {
    blocking(&app, move |a| a.db.clear_history(id)).await
}

#[tauri::command]
pub async fn saved(app: S<'_>) -> Result<Vec<Saved>> {
    blocking(&app, |a| a.db.saved()).await
}

#[tauri::command]
pub async fn put_saved(app: S<'_>, mut item: Saved) -> Result<Saved> {
    blocking(&app, move |a| {
        if item.name.trim().is_empty() {
            return Err(AppError::input("Give it a name first."));
        }
        if item.id.is_empty() {
            item.id = crate::service::new_id();
        }
        item.updated_at = now();
        a.db.put_saved(&item)?;
        Ok(item)
    })
    .await
}

#[tauri::command]
pub async fn delete_saved(app: S<'_>, id: String) -> Result<()> {
    blocking(&app, move |a| a.db.delete_saved(&id)).await
}

#[tauri::command]
pub async fn ai_status(app: S<'_>) -> Result<AiStatus> {
    blocking(&app, |a| a.ai_status()).await
}

#[tauri::command]
pub async fn set_ai(app: S<'_>, settings: AiSettings, key: Option<String>) -> Result<AiStatus> {
    blocking(&app, move |a| {
        a.set_ai(settings, key)?;
        a.ai_status()
    })
    .await
}

#[tauri::command]
pub async fn ai_preview(
    app: S<'_>,
    connection: String,
    tables: Vec<(String, String)>,
) -> Result<String> {
    app.ai_preview(&connection, &tables).await
}

#[tauri::command]
pub async fn ai_generate(
    app: S<'_>,
    connection: String,
    question: String,
    tables: Vec<(String, String)>,
) -> Result<String> {
    app.ai_generate(&connection, &question, &tables).await
}

/// Makes the whole window larger, text included.
#[tauri::command]
pub fn set_zoom(window: tauri::WebviewWindow, percent: u32) -> Result<()> {
    window
        .set_zoom(f64::from(percent.clamp(80, 200)) / 100.0)
        .map_err(|e| crate::error::AppError::internal("The size could not be changed.").detail(e))
}
