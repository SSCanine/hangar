//! The Windows desktop for remote help: screens, capture (GDI, scaled while copying), input
//! (SendInput), the sharer's own input (low-level hooks that skip injected events) and the global
//! stop key. Runs only during a live session.

use super::input::{Button, OsInput, Rect};
use super::{out_size, Desk, Grab, Screen};
use anyhow::{bail, Result};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::{BOOL, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EnumDisplayMonitors, GdiFlush, GetDC, GetMonitorInfoW, ReleaseDC, SelectObject, SetBrushOrgEx,
    SetStretchBltMode, StretchBlt, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HALFTONE, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW, SRCCOPY,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, GetUserObjectInformationW, OpenInputDesktop, UOI_NAME};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, SendInput, UnregisterHotKey, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE,
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, VK_END,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DrawIconEx, GetCursorInfo, GetIconInfo, GetMessageW, GetSystemMetrics, PeekMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
    CURSORINFO, CURSOR_SHOWING, DI_NORMAL, ICONINFO, KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLKHF_LOWER_IL_INJECTED, LLMHF_INJECTED, LLMHF_LOWER_IL_INJECTED, MSG,
    MSLLHOOKSTRUCT, PM_NOREMOVE, SM_CXCURSOR, SM_CXVIRTUALSCREEN, SM_CYCURSOR, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WM_HOTKEY, WM_QUIT,
};

/// The sharer's last own (not injected) input, ms since 1970.
static LAST_LOCAL: AtomicI64 = AtomicI64::new(0);
/// The thread watching input and the stop key (0 = none).
static GUARD_THREAD: AtomicU32 = AtomicU32::new(0);
static ON_STOP: Mutex<Option<Arc<dyn Fn() + Send + Sync>>> = Mutex::new(None);
const HOTKEY_ID: i32 = 0x4A51;

#[derive(Default)]
pub struct WinDesk;

unsafe extern "system" fn add_monitor(m: HMONITOR, _dc: HDC, _r: *mut RECT, data: LPARAM) -> BOOL {
    let out = &mut *(data as *mut Vec<Screen>);
    let mut info: MONITORINFOEXW = std::mem::zeroed();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(m, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO) != 0 {
        let r = info.monitorInfo.rcMonitor;
        out.push(Screen {
            name: String::new(),
            rect: Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top },
            primary: info.monitorInfo.dwFlags & 1 != 0,
        });
    }
    1
}

unsafe extern "system" fn mouse_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 && l != 0 {
        let info = &*(l as *const MSLLHOOKSTRUCT);
        if info.flags & (LLMHF_INJECTED | LLMHF_LOWER_IL_INJECTED) == 0 {
            LAST_LOCAL.store(crate::store::now_ms(), Ordering::Relaxed);
        }
    }
    CallNextHookEx(null_mut(), code, w, l)
}

unsafe extern "system" fn key_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 && l != 0 {
        let info = &*(l as *const KBDLLHOOKSTRUCT);
        if info.flags & (LLKHF_INJECTED | LLKHF_LOWER_IL_INJECTED) == 0 {
            LAST_LOCAL.store(crate::store::now_ms(), Ordering::Relaxed);
        }
    }
    CallNextHookEx(null_mut(), code, w, l)
}

fn mouse(flags: u32, dx: i32, dy: i32, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, mouseData: data as _, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

/// The Windows input records for `i` (pure, so the encoding can be tested without sending).
pub(crate) fn encode(i: &OsInput) -> INPUT {
    match *i {
        OsInput::Move { x, y } => mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, x, y, 0),
        OsInput::Button { b, down } => {
            let f = match (b, down) {
                (Button::Left, true) => MOUSEEVENTF_LEFTDOWN,
                (Button::Left, false) => MOUSEEVENTF_LEFTUP,
                (Button::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
                (Button::Middle, false) => MOUSEEVENTF_MIDDLEUP,
                (Button::Right, true) => MOUSEEVENTF_RIGHTDOWN,
                (Button::Right, false) => MOUSEEVENTF_RIGHTUP,
            };
            mouse(f, 0, 0, 0)
        }
        OsInput::Wheel { dx, dy } => {
            if dx != 0 && dy == 0 {
                mouse(MOUSEEVENTF_HWHEEL, 0, 0, dx)
            } else {
                mouse(MOUSEEVENTF_WHEEL, 0, 0, dy)
            }
        }
        OsInput::Key { scan, ext, down } => {
            let mut f = KEYEVENTF_SCANCODE;
            if ext {
                f |= KEYEVENTF_EXTENDEDKEY;
            }
            if !down {
                f |= KEYEVENTF_KEYUP;
            }
            INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: 0, wScan: scan, dwFlags: f, time: 0, dwExtraInfo: 0 } } }
        }
    }
}

impl Desk for WinDesk {
    fn screens(&self) -> Vec<Screen> {
        let mut v: Vec<Screen> = Vec::new();
        unsafe {
            EnumDisplayMonitors(null_mut(), null(), Some(add_monitor), &mut v as *mut Vec<Screen> as LPARAM);
        }
        // Primary first, then left to right.
        v.sort_by_key(|s| (!s.primary, s.rect.x, s.rect.y));
        for (i, s) in v.iter_mut().enumerate() {
            s.name = if s.primary { format!("Screen {} (main)", i + 1) } else { format!("Screen {}", i + 1) };
        }
        v
    }

    fn desktop(&self) -> Rect {
        unsafe {
            Rect {
                x: GetSystemMetrics(SM_XVIRTUALSCREEN),
                y: GetSystemMetrics(SM_YVIRTUALSCREEN),
                w: GetSystemMetrics(SM_CXVIRTUALSCREEN),
                h: GetSystemMetrics(SM_CYVIRTUALSCREEN),
            }
        }
    }

    fn grab(&self, area: Rect, max_w: u32) -> Result<Grab> {
        let (ow, oh) = out_size(area.w, area.h, max_w);
        unsafe {
            let screen = GetDC(null_mut());
            if screen.is_null() {
                bail!("can't read the screen");
            }
            let mem = CreateCompatibleDC(screen);
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: ow,
                biHeight: -oh,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut bits: *mut c_void = null_mut();
            let dib = CreateDIBSection(screen, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if dib.is_null() || bits.is_null() || mem.is_null() {
                if !dib.is_null() {
                    DeleteObject(dib);
                }
                if !mem.is_null() {
                    DeleteDC(mem);
                }
                ReleaseDC(null_mut(), screen);
                bail!("can't make a picture of the screen");
            }
            let old = SelectObject(mem, dib);
            SetStretchBltMode(mem, HALFTONE);
            SetBrushOrgEx(mem, 0, 0, null_mut());
            let ok = StretchBlt(mem, 0, 0, ow, oh, screen, area.x, area.y, area.w, area.h, SRCCOPY);
            // The pointer, scaled like the picture.
            let mut ci: CURSORINFO = std::mem::zeroed();
            ci.cbSize = std::mem::size_of::<CURSORINFO>() as u32;
            if GetCursorInfo(&mut ci) != 0 && ci.flags & CURSOR_SHOWING != 0 && !ci.hCursor.is_null() {
                let sx = ow as f64 / area.w.max(1) as f64;
                let mut ii: ICONINFO = std::mem::zeroed();
                let (hx, hy) = if GetIconInfo(ci.hCursor, &mut ii) != 0 {
                    if !ii.hbmMask.is_null() {
                        DeleteObject(ii.hbmMask);
                    }
                    if !ii.hbmColor.is_null() {
                        DeleteObject(ii.hbmColor);
                    }
                    (ii.xHotspot as i32, ii.yHotspot as i32)
                } else {
                    (0, 0)
                };
                let p: POINT = ci.ptScreenPos;
                let x = ((p.x - area.x - hx) as f64 * sx) as i32;
                let y = ((p.y - area.y - hy) as f64 * sx) as i32;
                let cw = ((GetSystemMetrics(SM_CXCURSOR) as f64) * sx).max(12.0) as i32;
                let ch = ((GetSystemMetrics(SM_CYCURSOR) as f64) * sx).max(12.0) as i32;
                DrawIconEx(mem, x, y, ci.hCursor, cw, ch, 0, null_mut(), DI_NORMAL);
            }
            GdiFlush();
            let n = (ow * oh * 4) as usize;
            let bgra = std::slice::from_raw_parts(bits as *const u8, n).to_vec();
            SelectObject(mem, old);
            DeleteObject(dib);
            DeleteDC(mem);
            ReleaseDC(null_mut(), screen);
            if ok == 0 {
                bail!("can't read the screen");
            }
            Ok(Grab { w: ow as u32, h: oh as u32, bgra })
        }
    }

    fn secure(&self) -> bool {
        unsafe {
            // DESKTOP_READOBJECTS. On the secure desktop (UAC, Ctrl+Alt+Del) this is refused.
            let d = OpenInputDesktop(0, 0, 0x0001);
            if d.is_null() {
                return true;
            }
            let mut name = [0u16; 64];
            let mut need = 0u32;
            let ok = GetUserObjectInformationW(d as _, UOI_NAME, name.as_mut_ptr() as *mut c_void, (name.len() * 2) as u32, &mut need);
            CloseDesktop(d);
            if ok == 0 {
                return false;
            }
            let n = name.iter().position(|c| *c == 0).unwrap_or(name.len());
            !String::from_utf16_lossy(&name[..n]).eq_ignore_ascii_case("Default")
        }
    }

    fn send(&self, input: &[OsInput]) -> Result<()> {
        if input.is_empty() {
            return Ok(());
        }
        let v: Vec<INPUT> = input.iter().map(encode).collect();
        let sent = unsafe { SendInput(v.len() as u32, v.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
        if sent as usize != v.len() {
            // Blocked: usually a window running as administrator, or the secure desktop.
            bail!("Windows didn't take the input (an app running as administrator, or a security prompt, is in front)");
        }
        Ok(())
    }

    fn guard(&self, on_stop: Arc<dyn Fn() + Send + Sync>) -> bool {
        *ON_STOP.lock().unwrap_or_else(|e| e.into_inner()) = Some(on_stop);
        LAST_LOCAL.store(0, Ordering::Relaxed);
        if GUARD_THREAD.load(Ordering::SeqCst) != 0 {
            self.unguard_thread();
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("remote-help-guard".into())
            .spawn(move || unsafe {
                let mut msg: MSG = std::mem::zeroed();
                // Makes the thread's message queue before anyone posts to it.
                PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
                let me = GetCurrentThreadId();
                let module = GetModuleHandleW(null());
                let mh = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), module, 0);
                let kh = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_hook), module, 0);
                let hot = RegisterHotKey(null_mut(), HOTKEY_ID, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_END as u32) != 0;
                GUARD_THREAD.store(me, Ordering::SeqCst);
                let _ = tx.send(hot);
                while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                    if msg.message == WM_HOTKEY && msg.wParam == HOTKEY_ID as usize {
                        let f = ON_STOP.lock().unwrap_or_else(|e| e.into_inner()).clone();
                        if let Some(f) = f {
                            f();
                        }
                    }
                }
                if hot {
                    UnregisterHotKey(null_mut(), HOTKEY_ID);
                }
                if !mh.is_null() {
                    UnhookWindowsHookEx(mh);
                }
                if !kh.is_null() {
                    UnhookWindowsHookEx(kh);
                }
                let _ = GUARD_THREAD.compare_exchange(me, 0, Ordering::SeqCst, Ordering::SeqCst);
            })
            .ok();
        rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap_or(false)
    }

    fn unguard(&self) {
        *ON_STOP.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.unguard_thread();
    }

    fn last_local(&self) -> i64 {
        LAST_LOCAL.load(Ordering::Relaxed)
    }
}

impl WinDesk {
    fn unguard_thread(&self) {
        let t = GUARD_THREAD.swap(0, Ordering::SeqCst);
        if t != 0 {
            unsafe {
                PostThreadMessageW(t, WM_QUIT, 0, 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_is_encoded_for_send_input() {
        unsafe {
            let m = encode(&OsInput::Move { x: 100, y: 65535 });
            assert_eq!(m.r#type, INPUT_MOUSE);
            assert_eq!((m.Anonymous.mi.dx, m.Anonymous.mi.dy), (100, 65535));
            assert_eq!(m.Anonymous.mi.dwFlags, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK);

            let r = encode(&OsInput::Button { b: Button::Right, down: false });
            assert_eq!(r.Anonymous.mi.dwFlags, MOUSEEVENTF_RIGHTUP);

            let w = encode(&OsInput::Wheel { dx: 0, dy: -240 });
            assert_eq!(w.Anonymous.mi.dwFlags, MOUSEEVENTF_WHEEL);
            assert_eq!(w.Anonymous.mi.mouseData as i32, -240);
            let hw = encode(&OsInput::Wheel { dx: 120, dy: 0 });
            assert_eq!(hw.Anonymous.mi.dwFlags, MOUSEEVENTF_HWHEEL);

            let k = encode(&OsInput::Key { scan: 0x4B, ext: true, down: false });
            assert_eq!(k.r#type, INPUT_KEYBOARD);
            assert_eq!(k.Anonymous.ki.wVk, 0);
            assert_eq!(k.Anonymous.ki.wScan, 0x4B);
            assert_eq!(k.Anonymous.ki.dwFlags, KEYEVENTF_SCANCODE | KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP);
            let a = encode(&OsInput::Key { scan: 0x1E, ext: false, down: true });
            assert_eq!(a.Anonymous.ki.dwFlags, KEYEVENTF_SCANCODE);
        }
    }

    #[test]
    fn this_pc_lists_its_screens_with_the_main_one_first() {
        // Reads the monitor list only: nothing is captured, nothing on screen changes.
        let s = WinDesk.screens();
        assert!(!s.is_empty());
        assert!(s[0].primary);
        assert!(s.iter().all(|x| x.rect.w > 0 && x.rect.h > 0));
        let d = WinDesk.desktop();
        assert!(s.iter().all(|x| x.rect.x >= d.x && x.rect.x + x.rect.w <= d.x + d.w));
    }

    /// One real capture of the main screen, to check the capture code. Writes only where
    /// ASSIST_GRAB_OUT points; the caller deletes it right after. Run on purpose only:
    /// `ASSIST_GRAB_OUT=<file.jpg> cargo test grab_once -- --ignored`.
    #[test]
    #[ignore]
    fn grab_once() {
        let out = std::env::var("ASSIST_GRAB_OUT").expect("set ASSIST_GRAB_OUT");
        let d = WinDesk;
        let s = d.screens();
        let t = std::time::Instant::now();
        let g = d.grab(s[0].rect, super::super::MAX_WIDTH).unwrap();
        let grab_ms = t.elapsed().as_millis();
        let t = std::time::Instant::now();
        let j = super::super::encode_jpeg(&g, 60).unwrap();
        let enc_ms = t.elapsed().as_millis();
        let lit = g.bgra.chunks(4).filter(|p| p[0] as u32 + p[1] as u32 + p[2] as u32 > 30).count();
        println!("screen {:?} -> {}x{}, grab {grab_ms} ms, jpeg {enc_ms} ms, {} KB, {:.0}% not black, secure desktop: {}", s[0].rect, g.w, g.h, j.len() / 1024, 100.0 * lit as f64 / (g.w * g.h) as f64, d.secure());
        assert!(lit > 0, "the picture is all black");
        std::fs::write(out, j).unwrap();
    }
}
