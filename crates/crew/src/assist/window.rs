//! Small window helpers the apps use for remote help's own windows (the question, the bar and the
//! border): show them on top without taking focus, and let clicks pass through the border.
//! A window is given as its raw handle (`HWND` as an integer). Other systems: no effect.

#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWNOACTIVATE,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

/// Shows the window on top of everything without taking focus from what the person is doing.
pub fn show_on_top(hwnd: isize) {
    #[cfg(windows)]
    unsafe {
        let h = hwnd as windows_sys::Win32::Foundation::HWND;
        ShowWindow(h, SW_SHOWNOACTIVATE);
        SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    #[cfg(not(windows))]
    let _ = hwnd;
}

/// The window never takes focus, stays out of Alt+Tab, and clicks go through it to what's below.
pub fn click_through(hwnd: isize) {
    #[cfg(windows)]
    unsafe {
        let h = hwnd as windows_sys::Win32::Foundation::HWND;
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex | (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT) as isize);
    }
    #[cfg(not(windows))]
    let _ = hwnd;
}
