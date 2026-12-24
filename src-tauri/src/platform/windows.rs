// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Windows 11 shows its snap layouts only when the pointer is over something that answers
//! `HTMAXBUTTON`. The page cannot answer that, so an invisible child window sits exactly
//! over the drawn maximise button and answers for it. The page still draws every state.
use super::{Sealed, WindowChrome};
use crate::error::{AppError, Result};
use std::sync::OnceLock;
use tauri::{Emitter, Manager, WebviewWindow, WindowEvent};
use windows::Win32::Foundation::{COLORREF, HLOCAL, HWND, LPARAM, LRESULT, LocalFree, WPARAM};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

pub struct Windows;

/// Calls one of the two DPAPI functions, which allocate their own output.
fn dpapi(
    data: &[u8],
    call: impl FnOnce(&CRYPT_INTEGER_BLOB, &mut CRYPT_INTEGER_BLOB) -> windows::core::Result<()>,
) -> Result<Vec<u8>> {
    let failed = |e: &dyn std::fmt::Display| {
        AppError::internal("Windows could not protect the kept rows.").detail(e)
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(data.len()).map_err(|e| failed(&e))?,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    call(&input, &mut output).map_err(|e| failed(&e))?;
    // SAFETY: on success Windows gives a buffer of this length, which is ours to free.
    let out = unsafe {
        let v = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(output.pbData.cast())));
        v
    };
    Ok(out)
}

impl Sealed for Windows {
    fn seal(plain: &[u8]) -> Result<Vec<u8>> {
        // SAFETY: both structures are valid for the call.
        dpapi(plain, |i, o| unsafe {
            CryptProtectData(i, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, o)
        })
    }
    fn unseal(sealed: &[u8]) -> Result<Vec<u8>> {
        // SAFETY: both structures are valid for the call.
        dpapi(sealed, |i, o| unsafe {
            CryptUnprotectData(i, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, o)
        })
    }
}

/// Sizes in CSS pixels, matching `.window-button` in the title bar.
const BUTTON: f64 = 46.0;
const HEIGHT: f64 = 36.0;

static APP: OnceLock<WebviewWindow> = OnceLock::new();

fn tell(state: &str) {
    if let Some(w) = APP.get() {
        let _ = w.emit("maximize-button", state);
    }
}

unsafe extern "system" fn on_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => return LRESULT(HTMAXBUTTON as isize),
        WM_NCMOUSEMOVE => {
            let mut t = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE | TME_NONCLIENT,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: `t` is a valid structure for the length of the call.
            let _ = unsafe { TrackMouseEvent(&mut t) };
            tell("hover");
            return LRESULT(0);
        }
        WM_NCMOUSELEAVE => {
            tell("idle");
            return LRESULT(0);
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
            tell("pressed");
            return LRESULT(0);
        }
        WM_NCLBUTTONUP => {
            tell("hover");
            if let Some(w) = APP.get() {
                let _ = if w.is_maximized().unwrap_or(false) {
                    w.unmaximize()
                } else {
                    w.maximize()
                };
            }
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: the arguments are passed on exactly as Windows gave them.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn place(child: HWND, window: &WebviewWindow) {
    let (Ok(size), Ok(scale)) = (window.inner_size(), window.scale_factor()) else {
        return;
    };
    let width = (BUTTON * scale).round() as i32;
    let x = size.width as i32 - 2 * width;
    // SAFETY: `child` is a window this module created and never destroys itself.
    let _ = unsafe {
        SetWindowPos(
            child,
            Some(HWND_TOP),
            x,
            0,
            width,
            (HEIGHT * scale).round() as i32,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
    };
}

fn create(parent: HWND) -> windows::core::Result<HWND> {
    // SAFETY: plain window creation; the class name and procedure live for the whole process.
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: instance,
            lpszClassName: w!("QuerywellMaximizeArea"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&class);
        let child = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_NOREDIRECTIONBITMAP,
            class.lpszClassName,
            w!("Maximize"),
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            Some(instance),
            None,
        )?;
        SetLayeredWindowAttributes(child, COLORREF(0), 255, LWA_ALPHA)?;
        Ok(child)
    }
}

impl WindowChrome for Windows {
    fn attach(window: &WebviewWindow) {
        let Ok(parent) = window.hwnd() else { return };
        let _ = APP.set(window.clone());
        match create(HWND(parent.0)) {
            Ok(child) => {
                place(child, window);
                let raw = child.0 as isize;
                let app = window.app_handle().clone();
                window.on_window_event(move |e| {
                    if matches!(
                        e,
                        WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }
                    ) && let Some(w) = app.get_webview_window("main")
                    {
                        place(HWND(raw as *mut _), &w);
                    }
                });
            }
            // The drawn button still works; only the snap menu is missing.
            Err(e) => tracing::warn!("snap layouts are unavailable: {e}"),
        }
    }
}
