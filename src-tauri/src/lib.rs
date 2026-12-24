// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

pub mod commands;
pub mod core;
pub mod db;
pub mod drivers;
pub mod error;
pub mod platform;
pub mod service;

use platform::{Platform, WindowChrome};
use service::App;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::Manager;
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
use tauri_plugin_window_state::StateFlags;

/// TLS code in several crates looks up one process-wide provider.
#[allow(deprecated)]
pub fn install_crypto() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// The window's place is kept beside the other data. The plugin joins this to the usual
/// folder, and an absolute path replaces it.
fn window_file() -> String {
    std::env::var_os("QUERYWELL_DATA_DIR")
        .filter(|d| !d.is_empty())
        .and_then(|d| std::path::absolute(d).ok())
        .map_or_else(
            || ".window-state.json".into(),
            |d| d.join("window-state.json").to_string_lossy().into_owned(),
        )
}

/// The usual data folder, or the one named in `QUERYWELL_DATA_DIR`, which keeps its
/// passwords under a separate name in the vault.
fn data_dir(app: &tauri::App) -> tauri::Result<(PathBuf, &'static str)> {
    match std::env::var_os("QUERYWELL_DATA_DIR") {
        Some(d) if !d.is_empty() => Ok((PathBuf::from(d), "Querywell (custom folder)")),
        _ => Ok((app.path().app_data_dir()?, "Querywell")),
    }
}

/// Without a menu, copy and paste would not work in text boxes on macOS. Undo, close and the
/// like are left out, because the page handles those keys itself.
fn mac_menu(app: &tauri::AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{MenuBuilder, SubmenuBuilder};
    let own = SubmenuBuilder::new(app, "Querywell")
        .hide()
        .hide_others()
        .show_all()
        .separator()
        .quit()
        .build()?;
    let edit = SubmenuBuilder::new(app, "Edit")
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;
    MenuBuilder::new(app).items(&[&own, &edit]).build()
}

pub fn run() {
    install_crypto();
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .with_writer(std::io::stderr)
        .init();
    let mut app = tauri::Builder::default();
    if cfg!(target_os = "macos") {
        app = app.menu(mac_menu);
    }
    let built = app
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_filename(window_file())
                .with_state_flags(StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED)
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        .setup(|app| {
            let (dir, vault) = data_dir(app)?;
            match std::fs::create_dir_all(&dir)
                .map_err(Into::into)
                .and_then(|()| App::open(dir.clone(), vault))
            {
                Ok(state) => {
                    app.manage(Arc::new(state));
                }
                Err(e) => {
                    // The window is useless without its data, so say why and stop.
                    app.dialog()
                        .message(format!(
                            "{}\n\nFolder: {}\n{}",
                            e.message,
                            dir.display(),
                            e.detail.unwrap_or_default()
                        ))
                        .title("Querywell cannot start")
                        .kind(MessageDialogKind::Error)
                        .blocking_show();
                    std::process::exit(1);
                }
            }
            if let Some(w) = app.get_webview_window("main") {
                Platform::attach(&w);
            }
            Ok(())
        })
        .invoke_handler(commands::handler())
        .run(tauri::generate_context!());
    if let Err(e) = built {
        tracing::error!("Querywell stopped: {e}");
        std::process::exit(1);
    }
}
