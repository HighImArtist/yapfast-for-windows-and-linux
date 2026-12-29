//! The overlay's window on Windows: layered, above everything, never given the
//! focus and passing every click through. Nothing is injected into a game, so
//! one running in exclusive fullscreen draws over it; borderless fullscreen
//! and windowed games do not.

use std::error::Error;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use cosmic_text::{FontSystem, SwashCache};
use windows_sys::Win32::Foundation::{HWND, POINT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetMonitorInfoW,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow, SelectObject,
};
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_UNAWARE, SetThreadDpiAwarenessContext};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetForegroundWindow, HWND_TOPMOST, MSG,
    PM_REMOVE, PeekMessageW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SetWindowPos, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use super::{Canvas, MARGIN, Painter, Shown, paint};

pub fn supported() -> bool {
    true
}

pub(super) fn run(receive: Receiver<Shown>) -> Result<(), Box<dyn Error>> {
    // Its sizes are the desktop's logical ones, so Windows scales it with
    // everything else on a high-resolution screen.
    // SAFETY: a constant the system defines, set for this thread alone.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_UNAWARE) };
    let mut window: HWND = null_mut();
    let mut painter: Option<Painter> = None;
    loop {
        let next = match receive.recv_timeout(Duration::from_millis(250)) {
            Ok(shown) => Some(shown),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        if !window.is_null() {
            keep_up(window);
        }
        let Some(mut shown) = next else { continue };
        while let Ok(later) = receive.try_recv() {
            shown = later;
        }
        let (speakers, corner) = shown;
        if speakers.is_empty() {
            close(&mut window);
            continue;
        }
        let painter = painter.get_or_insert_with(|| Painter {
            fonts: FontSystem::new(),
            cache: SwashCache::new(),
        });
        let canvas = paint(painter, &speakers, corner % 2 == 1);
        if window.is_null() {
            window = open()?;
        }
        present(window, &canvas, corner)?;
        // SAFETY: the window was made by this thread and is still open.
        unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
        keep_up(window);
    }
    close(&mut window);
    Ok(())
}

/// A bare window of the system's own "STATIC" class: all it shows is the
/// picture given to it.
fn open() -> std::io::Result<HWND> {
    let class: Vec<u16> = "STATIC".encode_utf16().chain([0]).collect();
    let style =
        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
    // SAFETY: a NUL-terminated class name; no parent, menu or data.
    let window = unsafe {
        CreateWindowExW(
            style,
            class.as_ptr(),
            null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        )
    };
    if window.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    Ok(window)
}

fn close(window: &mut HWND) {
    if !window.is_null() {
        // SAFETY: made by this thread and not yet destroyed.
        unsafe { DestroyWindow(*window) };
        *window = null_mut();
    }
}

/// Answers the system's messages and returns to the top, which a game that
/// came to the front may have taken.
fn keep_up(window: HWND) {
    // SAFETY: MSG is plain data the system fills in; the window is open.
    unsafe {
        let mut message: MSG = std::mem::zeroed();
        while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
            DispatchMessageW(&message);
        }
        let stay = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        SetWindowPos(window, HWND_TOPMOST, 0, 0, 0, 0, stay);
    }
}

/// Gives the window its picture and its place: a corner of the screen the
/// front window is on.
fn present(window: HWND, canvas: &Canvas, corner: usize) -> std::io::Result<()> {
    let (width, height) = (canvas.width as i32, canvas.height as i32);
    // SAFETY: every handle made here is released before returning, and the
    // bitmap's memory is `width * height` pixels, as many as the canvas has.
    unsafe {
        let mut screen = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..std::mem::zeroed()
        };
        let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
        if GetMonitorInfoW(monitor, &mut screen) == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let area = screen.rcMonitor;
        let at = POINT {
            x: if corner % 2 == 1 {
                area.right - MARGIN - width
            } else {
                area.left + MARGIN
            },
            y: if corner >= 2 {
                area.bottom - MARGIN - height
            } else {
                area.top + MARGIN
            },
        };
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Negative: the first row is the top one.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let memory = CreateCompatibleDC(null_mut());
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(memory, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bitmap.is_null() {
            DeleteDC(memory);
            return Err(std::io::Error::last_os_error());
        }
        // Premultiplied ARGB words are the BGRA bytes the system blends.
        std::ptr::copy_nonoverlapping(canvas.pixels.as_ptr(), bits.cast(), canvas.pixels.len());
        let before = SelectObject(memory, bitmap);
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let size = SIZE {
            cx: width,
            cy: height,
        };
        let from = POINT { x: 0, y: 0 };
        let given = UpdateLayeredWindow(
            window,
            null_mut(),
            &at,
            &size,
            memory,
            &from,
            0,
            &blend,
            ULW_ALPHA,
        );
        let failed = (given == 0).then(std::io::Error::last_os_error);
        SelectObject(memory, before);
        DeleteObject(bitmap);
        DeleteDC(memory);
        failed.map_or(Ok(()), Err)
    }
}
