//! Keeps a window steady while it's dragged between monitors of different
//! scales, on Windows.
//!
//! As the scale changes, Windows says where the window goes at the new one,
//! and picks a place that keeps it under the pointer and on the monitor it
//! came to. winit puts it elsewhere, often back over the monitor it left,
//! whose scale then comes back: the window grew or shrank with every move of
//! the mouse and didn't get across. Here it goes where Windows says, at the
//! size that keeps what's in it as large as it was.

use std::cell::Cell;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM},
    UI::{
        HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetWindowLongW, GetWindowRect, SWP_NOMOVE,
            SWP_NOSIZE, WINDOWPOS, WM_DPICHANGED, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE,
            WM_GETDPISCALEDSIZE, WM_NCDESTROY, WM_WINDOWPOSCHANGING,
        },
    },
};

/// Tells this subclass of the window from the one that owns its icons.
const SUBCLASS_ID: usize = 1;

thread_local! {
    /// The window being moved or resized by hand, of which there is one at
    /// most: Windows holds the thread until it's let go.
    static DRAGGED: Cell<HWND> = const { Cell::new(std::ptr::null_mut()) };
    /// Where Windows wants that window, while its scale changes.
    static PLACE: Cell<Option<RECT>> = const { Cell::new(None) };
}

/// Keeps `window` steady from now on. Call it on the window's thread; a second
/// call changes nothing.
pub fn steady(window: HWND) {
    // SAFETY: the caller owns the live window on this thread, and the subclass
    // keeps nothing of its own.
    unsafe {
        SetWindowSubclass(window, Some(steadied), SUBCLASS_ID, 0);
    }
}

unsafe extern "system" fn steadied(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    let dragged = DRAGGED.get() == window;
    // SAFETY: the subclass runs on the window's thread, and each message's
    // pointer is what Windows documents for it.
    unsafe {
        match message {
            WM_NCDESTROY => {
                RemoveWindowSubclass(window, Some(steadied), id);
                if dragged {
                    DRAGGED.set(std::ptr::null_mut());
                }
            }
            WM_ENTERSIZEMOVE => DRAGGED.set(window),
            WM_EXITSIZEMOVE => DRAGGED.set(std::ptr::null_mut()),
            WM_GETDPISCALEDSIZE if dragged => {
                if let Some(size) = scaled(window, wparam as u32) {
                    *(lparam as *mut SIZE) = size;
                    return 1;
                }
            }
            WM_DPICHANGED if dragged => {
                let last = PLACE.replace(Some(*(lparam as *const RECT)));
                let result = DefSubclassProc(window, message, wparam, lparam);
                PLACE.set(last);
                return result;
            }
            WM_WINDOWPOSCHANGING if dragged => {
                let to = &mut *(lparam as *mut WINDOWPOS);
                if let Some(place) = PLACE.get()
                    && to.flags & (SWP_NOMOVE | SWP_NOSIZE) == 0
                {
                    to.x = place.left;
                    to.y = place.top;
                    to.cx = place.right - place.left;
                    to.cy = place.bottom - place.top;
                }
            }
            _ => {}
        }
        DefSubclassProc(window, message, wparam, lparam)
    }
}

/// How large the window is at `dpi`, frame and all, with what's in it as
/// large as it is now. Windows' own answer scales the frame along, which
/// doesn't grow by as much.
fn scaled(window: HWND, dpi: u32) -> Option<SIZE> {
    let (mut frame, mut inside) = (RECT::default(), RECT::default());
    // SAFETY: these read the window's state into the two rectangles.
    let (now, style, ex_style) = unsafe {
        if GetWindowRect(window, &mut frame) == 0 || GetClientRect(window, &mut inside) == 0 {
            return None;
        }
        (
            GetDpiForWindow(window),
            GetWindowLongW(window, GWL_STYLE) as u32,
            GetWindowLongW(window, GWL_EXSTYLE) as u32,
        )
    };
    if now == 0 || dpi == 0 {
        return None;
    }
    let edges = |dpi| {
        let mut around = RECT::default();
        // SAFETY: only writes the rectangle passed.
        (unsafe { AdjustWindowRectExForDpi(&mut around, style, 0, ex_style, dpi) } != 0)
            .then_some((around.right - around.left, around.bottom - around.top))
    };
    let kept = (
        frame.right - frame.left - inside.right,
        frame.bottom - frame.top - inside.bottom,
    );
    // Without the system title bar the window draws over Windows' frame.
    let around = if edges(now) == Some(kept) {
        edges(dpi)?
    } else {
        kept
    };
    let grown = |length: i32| (f64::from(length) * f64::from(dpi) / f64::from(now)).round() as i32;
    Some(SIZE {
        cx: grown(inside.right) + around.0,
        cy: grown(inside.bottom) + around.1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SWP_NOACTIVATE,
        SWP_NOZORDER, SendMessageW, SetWindowPos, WNDCLASSW, WS_OVERLAPPEDWINDOW,
    };

    /// Puts the window elsewhere than Windows says as its scale changes, as
    /// winit does.
    unsafe extern "system" fn elsewhere(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        // SAFETY: the window's own procedure, with the message's own pointer.
        unsafe {
            if message == WM_DPICHANGED {
                let at = *(lparam as *const RECT);
                let flags = SWP_NOZORDER | SWP_NOACTIVATE;
                let none = std::ptr::null_mut();
                SetWindowPos(window, none, at.left - 300, at.top, 640, 480, flags);
                return 0;
            }
            DefWindowProcW(window, message, wparam, lparam)
        }
    }

    #[test]
    fn a_dragged_window_goes_where_windows_says_as_its_scale_changes() {
        let class = windows_sys::w!("YapfastWindowScaleTest");
        let place = |window| {
            let mut frame = RECT::default();
            // SAFETY: only writes the rectangle.
            assert!(unsafe { GetWindowRect(window, &mut frame) } != 0);
            (frame.left, frame.top, frame.right, frame.bottom)
        };
        // SAFETY: the class and its window are this test's own, on this thread.
        unsafe {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(elsewhere),
                lpszClassName: class,
                ..Default::default()
            });
            let none = std::ptr::null_mut();
            let style = WS_OVERLAPPEDWINDOW;
            let window = CreateWindowExW(
                0,
                class,
                class,
                style,
                400,
                100,
                700,
                500,
                none,
                none,
                none,
                std::ptr::null(),
            );
            assert!(!window.is_null());
            steady(window);
            steady(window);
            let said = RECT {
                left: 420,
                top: 110,
                right: 1200,
                bottom: 700,
            };
            let changes = || {
                let at = std::ptr::from_ref(&said) as LPARAM;
                SendMessageW(window, WM_DPICHANGED, 144 | (144 << 16), at);
            };
            // By the keyboard or a program the window's own choice stays.
            changes();
            assert_eq!(place(window), (120, 110, 760, 590));
            SendMessageW(window, WM_ENTERSIZEMOVE, 0, 0);
            changes();
            assert_eq!(place(window), (420, 110, 1200, 700));
            // What it's asked for its size keeps the inside as it was.
            let mut inside = RECT::default();
            GetClientRect(window, &mut inside);
            let now = GetDpiForWindow(window);
            let mut size = SIZE::default();
            let at = std::ptr::from_mut(&mut size) as LPARAM;
            assert_eq!(
                SendMessageW(window, WM_GETDPISCALEDSIZE, (now * 2) as usize, at),
                1
            );
            let mut around = RECT::default();
            let ex_style = GetWindowLongW(window, GWL_EXSTYLE) as u32;
            let style = GetWindowLongW(window, GWL_STYLE) as u32;
            AdjustWindowRectExForDpi(&mut around, style, 0, ex_style, now * 2);
            assert_eq!(
                (size.cx, size.cy),
                (
                    inside.right * 2 + around.right - around.left,
                    inside.bottom * 2 + around.bottom - around.top
                )
            );
            // The drag's end hands the window back.
            SendMessageW(window, WM_EXITSIZEMOVE, 0, 0);
            changes();
            assert_eq!(place(window), (120, 110, 760, 590));
            DestroyWindow(window);
        }
    }
}
