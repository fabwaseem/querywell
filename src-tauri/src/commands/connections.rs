// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

use super::{S, blocking};
use crate::db::Profile;
use crate::drivers::catalog::{Catalog, Detail};
use crate::error::Result;
use crate::service::live::{Connected, NewSecrets};
use std::sync::Arc;

#[tauri::command]
pub async fn connections(app: S<'_>) -> Result<Vec<Profile>> {
    blocking(&app, |a| a.db.profiles()).await
}

#[tauri::command]
pub async fn save_connection(app: S<'_>, profile: Profile, secrets: NewSecrets) -> Result<Profile> {
    blocking(&app, move |a| a.save_connection(profile, secrets)).await
}

#[tauri::command]
pub async fn delete_connection(app: S<'_>, id: String) -> Result<()> {
    blocking(&app, move |a| a.delete_connection(&id)).await
}

#[tauri::command]
pub async fn test_connection(
    app: S<'_>,
    profile: Profile,
    secrets: NewSecrets,
) -> Result<Connected> {
    app.test(profile, secrets).await
}

#[tauri::command]
pub async fn connect(app: S<'_>, id: String) -> Result<Connected> {
    app.connect(&id).await
}

#[tauri::command]
pub async fn disconnect(app: S<'_>, id: String) -> Result<()> {
    app.disconnect(&id);
    Ok(())
}

#[tauri::command]
pub async fn trust_host(
    app: S<'_>,
    host: String,
    port: u16,
    algorithm: String,
    fingerprint: String,
) -> Result<()> {
    blocking(&app, move |a| {
        a.db.trust_host(&host, port, &algorithm, &fingerprint)
    })
    .await
}

#[tauri::command]
pub async fn create_sample(app: S<'_>) -> Result<Profile> {
    blocking(&app, |a| a.create_sample()).await
}

#[tauri::command]
pub async fn catalog(app: S<'_>, connection: String, refresh: bool) -> Result<Arc<Catalog>> {
    app.live(&connection)?.catalog(refresh).await
}

#[tauri::command]
pub async fn table_detail(
    app: S<'_>,
    connection: String,
    schema: String,
    table: String,
) -> Result<Detail> {
    app.live(&connection)?.detail(&schema, &table).await
}
