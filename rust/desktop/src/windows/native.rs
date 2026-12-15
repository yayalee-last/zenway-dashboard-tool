//! `show()` activates a previously hidden Tao window on Windows. Use Win32 for
//! both show and hide so a hover never takes focus from the foreground app.
use super::{Rect, Result, WebviewWindow, error};

#[cfg(windows)]
pub(super) fn present(window: &WebviewWindow, rect: Rect, top: bool, focus: bool) -> Result {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_SHOWWINDOW,
        SetForegroundWindow, SetWindowPos,
    };
    let hwnd = window.hwnd().map_err(error)?.0;
    let z_order = if top { HWND_TOPMOST } else { HWND_NOTOPMOST };
    // SAFETY: The caller runs on the window's UI thread. The HWND comes from
    // this live WebviewWindow and is never retained across events or IPC calls.
    unsafe {
        if SetWindowPos(
            hwnd,
            z_order,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
        ) == 0
        {
            return Err(error(std::io::Error::last_os_error()));
        }
        if focus {
            SetForegroundWindow(hwnd);
        }
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn hide(window: &WebviewWindow) -> Result {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
    let hwnd = window.hwnd().map_err(error)?.0;
    // SAFETY: Same UI-thread lifetime as in present. The return value reports
    // previous visibility, so zero is expected for an already hidden window.
    if window.is_visible().map_err(error)? {
        unsafe { ShowWindow(hwnd, SW_HIDE) };
    }
    Ok(())
}

#[cfg(not(windows))]
pub(super) fn present(window: &WebviewWindow, rect: Rect, top: bool, focus: bool) -> Result {
    window
        .set_position(tauri::PhysicalPosition::new(rect.x, rect.y))
        .map_err(error)?;
    window
        .set_size(tauri::PhysicalSize::new(
            rect.width as u32,
            rect.height as u32,
        ))
        .map_err(error)?;
    window.set_always_on_top(top).map_err(error)?;
    window.show().map_err(error)?;
    if focus {
        window.set_focus().map_err(error)?;
    }
    Ok(())
}

#[cfg(not(windows))]
pub(super) fn hide(window: &WebviewWindow) -> Result {
    window.hide().map_err(error)
}
