//! One hotkey puts listed apps in their places. Pressing it again puts them back.
use crate::cfg::Config;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub type Saved = Vec<(isize, WINDOWPLACEMENT)>;

fn process(h: HWND) -> String {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let (mut b, mut n) = ([0u16; 520], 520u32);
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(p);
        let path = if ok { String::from_utf16_lossy(&b[..n as usize]) } else { String::new() };
        let name = path.rsplit('\\').next().unwrap_or("");
        name.strip_suffix(".exe").unwrap_or(name).to_string()
    }
}

/// Ordinary windows that are on screen: titled, not minimized, not hidden by Windows, not tool windows.
fn windows() -> Vec<HWND> {
    unsafe extern "system" fn cb(h: HWND, v: LPARAM) -> BOOL {
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        let mut cloak = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloak as *mut _ as _, 4);
        if IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() && cloak == 0 && ex & WS_EX_TOOLWINDOW.0 == 0 && GetWindowTextLengthW(h) > 0 {
            (*(v.0 as *mut Vec<HWND>)).push(h);
        }
        true.into()
    }
    let mut v = vec![];
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

/// `share` is x, y, width and height as parts of `area`.
pub fn place(area: RECT, share: [f32; 4]) -> RECT {
    let (w, h) = ((area.right - area.left) as f32, (area.bottom - area.top) as f32);
    let x = |v: f32| area.left + (v.clamp(0., 1.) * w).round() as i32;
    let y = |v: f32| area.top + (v.clamp(0., 1.) * h).round() as i32;
    RECT { left: x(share[0]), top: y(share[1]), right: x(share[0] + share[2]), bottom: y(share[1] + share[3]) }
}

/// Arranges, or restores if `saved` holds an earlier arrangement. Returns what to restore next time.
pub fn toggle(c: &Config, monitors: &[RECT], saved: Saved) -> Saved {
    unsafe {
        if !saved.is_empty() {
            for (h, p) in saved {
                if IsWindow(Some(HWND(h as _))).as_bool() {
                    let _ = SetWindowPlacement(HWND(h as _), &p);
                }
            }
            return vec![];
        }
        let mut out = vec![];
        for h in windows() {
            let name = process(h);
            let Some(slot) = c.arrange.iter().find(|s| s.process.eq_ignore_ascii_case(&name)) else { continue };
            let Some(m) = monitors.get(slot.monitor.saturating_sub(1)).or(monitors.last()) else { continue };
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            if !GetMonitorInfoW(MonitorFromRect(m, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() || GetWindowPlacement(h, &mut p).is_err() {
                continue;
            }
            out.push((h.0 as isize, p));
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            // Windows have an invisible resize border; without this, neighbors would show gaps.
            let (mut full, mut seen) = (RECT::default(), RECT::default());
            let _ = GetWindowRect(h, &mut full);
            let _ = DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut seen as *mut _ as _, 16);
            let r = place(mi.rcWork, slot.at);
            let (l, t) = (r.left - (seen.left - full.left), r.top - (seen.top - full.top));
            let (rt, b) = (r.right + (full.right - seen.right), r.bottom + (full.bottom - seen.bottom));
            let _ = SetWindowPos(h, None, l, t, rt - l, b - t, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slots_tile_without_gaps() {
        let a = RECT { left: 2560, top: 0, right: 5120, bottom: 1380 };
        let (l, r) = (place(a, [0., 0., 0.62, 1.]), place(a, [0.62, 0., 0.38, 1.]));
        assert_eq!((l.left, l.right, r.left, r.right, r.bottom), (2560, 4147, 4147, 5120, 1380));
    }
}
