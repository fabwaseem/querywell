// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

fn main() {
    // The manifest declares Windows 10 and 11, which the title bar's snap area needs.
    let windows = tauri_build::WindowsAttributes::new().app_manifest(include_str!("app.manifest"));
    if let Err(e) =
        tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
    {
        println!("cargo:warning={e:#}");
        std::process::exit(1);
    }
}
