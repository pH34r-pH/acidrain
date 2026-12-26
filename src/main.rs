//! acidrain: a live desktop that stays out of the way. See README.md.
#![windows_subsystem = "windows"]
mod arrange;
mod audio;
mod cfg;
mod city;
mod demo;
mod forms;
mod gfx;
mod hist;
mod live;
mod plan;
mod scene;
mod skin;
mod sys;
mod t3;
mod world;

use cfg::Config;
use city::{City, Colors, Flow};
use gfx::*;
use hist::Hist;
use plan::Plan;
use scene::{Action, Id, World};
use std::cell::{Cell, RefCell};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};
use sys::Stats;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    static REPAINT: Cell<bool> = const { Cell::new(false) };
    /// Set while window styling is on: the colors, and the window that was last active.
    static STYLE: RefCell<Option<(Config, HWND)>> = const { RefCell::new(None) };
}
const BARS: usize = 40;

struct View {
    id: Id,
    at: [f32; 4],
    ops: Vec<Op>,
    zones: Vec<([f32; 4], Action)>,
}
struct Screen {
    side: usize,
    rect: RECT,
    scale: f32,
    win: HWND,
    wall: Option<City>,
    views: Vec<View>,
    bars: [i32; BARS],
    covered: bool,
    /// covered edge to edge, taskbar included
    game: bool,
}
struct Skin {
    primary: u32,
    secondary: u32,
    warning: u32,
}
impl Skin {
    fn of(c: &Config) -> Skin {
        Skin { primary: Config::color(&c.primary), secondary: Config::color(&c.secondary), warning: Config::color(&c.warning) }
    }
}

impl Screen {
    fn px(&self, r: [f32; 4]) -> Px {
        let f = |v: f32| (v * self.scale).round() as i32;
        Px { x: f(r[0]), y: f(r[1]), w: f(r[2]), h: f(r[3]) }
    }
    /// Builds the city for this monitor. Needed again when colors, fonts or home change.
    fn build(&mut self, k: &Skin, c: &Config) -> Result<()> {
        let (w, h) = (self.rect.right - self.rect.left, self.rect.bottom - self.rect.top);
        let colors = Colors { primary: k.primary, secondary: k.secondary, warning: k.warning, house: c.house_colors.clamp(0., 1.) };
        // Chat comes and goes, so it brings its own shade.
        let quiet: Vec<[f32; 4]> = scene::panels(self.side).iter().filter(|p| p.0 != Id::Chat).map(|p| p.1).collect();
        self.wall = None; // free the old one first
        self.wall = Some(City::new(self.side, w, h, colors, c.home, &quiet)?);
        Ok(())
    }
    fn clip_panels(&self, dc: HDC) {
        for v in self.views.iter().filter(|v| !v.ops.is_empty()) {
            let r = self.px(v.at);
            unsafe { ExcludeClipRect(dc, r.x, r.y, r.x + r.w, r.y + r.h) };
        }
    }
    /// Keeps wall and particle drawing out from under the visible panels and the bars.
    fn clip(&self, dc: HDC) {
        self.clip_panels(dc);
        unsafe {
            let r = self.px(scene::EQ);
            ExcludeClipRect(dc, r.x, r.y, r.x + r.w, r.y + r.h);
        }
    }
    /// Moves the light in the wall by `dt` seconds.
    fn animate(&mut self, dc: HDC, f: &Flow, dt: f32, amount: f32) {
        self.clip(dc);
        let skip: Vec<Px> = self.views.iter().filter(|v| !v.ops.is_empty()).map(|v| self.px(v.at)).collect();
        if let Some(w) = &mut self.wall {
            w.animate(dc, f, dt, amount, &skip);
        }
        Self::unclip(dc);
    }
    fn unclip(dc: HDC) {
        unsafe {
            SelectClipRgn(dc, None);
        }
    }
    /// Repaints the wall. Panels are redrawn right after, on top of their new background.
    fn paint_wall(&mut self, dc: HDC) {
        self.clip_panels(dc);
        if let Some(w) = &self.wall {
            w.show(dc);
        }
        Self::unclip(dc);
        self.views.iter_mut().filter(|v| !v.ops.is_empty()).for_each(|v| v.ops = vec![Op::Rect { x: 0., y: 0., w: 0., h: 0., col: 0 }]);
        self.bars = [-1; BARS];
    }
    fn paint_panels(&mut self, dc: HDC, ink: &Ink, w: &World) -> Result<()> {
        for i in 0..self.views.len() {
            let v = &mut self.views[i];
            let mut rec = scene::Rec { ink, ops: vec![], zones: vec![] };
            scene::draw(v.id, v.at, w, &mut rec);
            v.zones = rec.zones;
            if rec.ops == v.ops {
                continue;
            }
            v.ops = rec.ops;
            let r = self.px(self.views[i].at);
            let mut d = Dib::new(r.w, r.h)?;
            if let Some(w) = &self.wall {
                w.tint(&mut d, r);
            }
            let v = &self.views[i];
            ink.draw(&d, (v.at[0], v.at[1]), self.scale, &v.ops)?;
            d.blit(dc, r.x, r.y, r.w, r.h, 0, 0);
        }
        Ok(())
    }
    /// Bass meets at the gap between the monitors. Only bars that moved are redrawn.
    fn paint_bars(&mut self, dc: HDC, level: &[f32], c: &Skin) -> Result<()> {
        let a = self.px(scene::EQ);
        let pitch = a.w as f32 / BARS as f32;
        let bw = (pitch * 0.38) as i32;
        for i in 0..BARS {
            let k = if self.side == 0 { BARS - 1 - i } else { i };
            let h = 4 + (level[k] * (a.h - 4) as f32) as i32;
            if h == self.bars[i] {
                continue;
            }
            self.bars[i] = h;
            let r = Px { x: a.x + (i as f32 * pitch) as i32, y: a.y, w: bw, h: a.h };
            let mut d = Dib::new(r.w, r.h)?;
            if let Some(w) = &self.wall {
                w.tint(&mut d, r);
            }
            // Light rising off the water: a bright crest over a fading column
            let glow = rgb(c.secondary);
            for (i, q) in d.px().iter_mut().enumerate().skip(((r.h - h) * r.w) as usize) {
                let down = (i as i32 / r.w - (r.h - h)) as f32;
                let a = if down < 2. { 0.95 } else { 0.10 + 0.55 * (-down / 34.).exp() };
                *q = pack(mix(rgb(*q), glow, a));
            }
            d.blit(dc, r.x, r.y, r.w, r.h, 0, 0);
        }
        Ok(())
    }
}

fn monitors() -> Vec<RECT> {
    unsafe extern "system" fn cb(_: HMONITOR, _: HDC, r: *mut RECT, v: LPARAM) -> BOOL {
        (*(v.0 as *mut Vec<RECT>)).push(*r);
        true.into()
    }
    let mut v: Vec<RECT> = vec![];
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v.sort_by_key(|r| r.left);
    v
}
fn screens() -> Vec<Screen> {
    let m = monitors();
    let one = m.len() == 1;
    let make = |(i, r): (usize, &RECT)| {
        let side = if one { 1 } else { i % 2 };
        let views = scene::panels(side).iter().map(|(id, at)| View { id: *id, at: *at, ops: vec![], zones: vec![] }).collect();
        Screen { side, rect: *r, scale: (r.bottom - r.top) as f32 / 1440., win: HWND::default(), wall: None, views, bars: [-1; BARS], covered: false, game: false }
    };
    m.iter().enumerate().map(make).collect()
}

/// Finds the window that sits between the wallpaper and the icons.
fn desktop() -> Option<(HWND, Option<HWND>)> {
    unsafe {
        let progman = FindWindowW(w!("Progman"), None).ok()?;
        // Asks Explorer to split the wallpaper and the icons into separate layers.
        SendMessageTimeoutW(progman, 0x052C, WPARAM(0xD), LPARAM(1), SMTO_NORMAL, 1000, None);
        if let Ok(icons) = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None) {
            return Some((progman, Some(icons))); // Windows 11 24H2 and later
        }
        let mut w = HWND::default();
        while let Ok(next) = FindWindowExW(None, Some(w), w!("WorkerW"), None) {
            w = next;
            if FindWindowExW(Some(w), None, w!("SHELLDLL_DefView"), None).is_ok() {
                return FindWindowExW(None, Some(w), w!("WorkerW"), None).ok().map(|p| (p, None));
            }
        }
        None
    }
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            BeginPaint(h, &mut ps);
            let _ = EndPaint(h, &ps);
            REPAINT.set(true);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_NCHITTEST => LRESULT(-1), // HTTRANSPARENT
        _ => DefWindowProcW(h, m, w, l),
    }
}
fn attach(s: &mut Screen) -> Result<()> {
    unsafe {
        let (parent, icons) = desktop().ok_or(Error::from_hresult(E_FAIL))?;
        let (w, h) = (s.rect.right - s.rect.left, s.rect.bottom - s.rect.top);
        let mut at = [POINT { x: s.rect.left, y: s.rect.top }];
        MapWindowPoints(None, Some(parent), &mut at);
        let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        let module = GetModuleHandleW(None)?;
        s.win = CreateWindowExW(ex, w!("acidrain"), w!("acidrain"), WS_CHILD, at[0].x, at[0].y, w, h, Some(parent), None, Some(module.into()), None)?;
        SetLayeredWindowAttributes(s.win, COLORREF(0), 255, LWA_ALPHA)?;
        SetWindowPos(s.win, Some(icons.unwrap_or(HWND_TOP)), at[0].x, at[0].y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW)?;
        let _ = UpdateWindow(s.win);
        Ok(())
    }
}

/// Marks each screen that a single window fully covers.
fn find_covered(list: &mut [Screen]) {
    unsafe extern "system" fn cb(h: HWND, v: LPARAM) -> BOOL {
        let out = &mut *(v.0 as *mut Vec<RECT>);
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            return true.into();
        }
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        if ex & (WS_EX_TRANSPARENT.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 {
            return true.into(); // overlays you can see through
        }
        let (mut cloak, mut r, mut alpha, mut lwa) = (0u32, RECT::default(), 255u8, LWA_ALPHA);
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloak as *mut _ as _, 4);
        if ex & WS_EX_LAYERED.0 != 0 && (GetLayeredWindowAttributes(h, None, Some(&mut alpha), Some(&mut lwa)).is_err() || alpha < 255) {
            return true.into();
        }
        if cloak == 0 && DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, 16).is_ok() {
            out.push(r);
        }
        true.into()
    }
    let mut v: Vec<RECT> = vec![];
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut v as *mut _ as isize));
        for s in list {
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromRect(&s.rect, MONITOR_DEFAULTTONEAREST), &mut mi);
            let w = mi.rcWork;
            // Explorer's own desktop windows span every monitor, so skip anything larger than one.
            let one = |r: &RECT| r.right - r.left <= (s.rect.right - s.rect.left) + 40;
            let over = |w: RECT| v.iter().any(|r| one(r) && r.left <= w.left && r.top <= w.top && r.right >= w.right && r.bottom >= w.bottom);
            (s.covered, s.game) = (over(w), over(s.rect));
        }
    }
}

unsafe extern "system" fn foreground(_: HWINEVENTHOOK, _: u32, h: HWND, _: i32, _: i32, _: u32, _: u32) {
    STYLE.with_borrow_mut(|s| {
        if let Some((c, last)) = s {
            if *last != h {
                skin::window(*last, c, false);
                *last = h;
            }
            skin::window(h, c, true);
        }
    });
}
fn style(c: Option<&Config>) {
    let had = STYLE.with_borrow_mut(|s| std::mem::replace(s, c.map(|c| (c.clone(), unsafe { GetForegroundWindow() }))).is_some());
    if c.is_some() || had {
        skin::all_windows(c);
    }
}

/// The action under the cursor, only when the cursor is on the desktop itself and not on a window over it.
fn hover(list: &[Screen]) -> Option<Action> {
    unsafe {
        let mut p = POINT::default();
        GetCursorPos(&mut p).ok()?;
        let s = list.iter().find(|s| p.x >= s.rect.left && p.x < s.rect.right && p.y >= s.rect.top && p.y < s.rect.bottom)?;
        let (x, y) = ((p.x - s.rect.left) as f32 / s.scale, (p.y - s.rect.top) as f32 / s.scale);
        let hit = s.views.iter().flat_map(|v| &v.zones).find(|(z, _)| x >= z[0] && x < z[0] + z[2] && y >= z[1] && y < z[1] + z[3])?;
        let mut n = [0u16; 32];
        let len = GetClassNameW(GetAncestor(WindowFromPoint(p), GA_ROOT), &mut n) as usize;
        matches!(String::from_utf16_lossy(&n[..len]).as_str(), "Progman" | "WorkerW").then(|| hit.1.clone())
    }
}
fn open(what: &str) {
    let t = if what.starts_with("https://") { what.into() } else { format!("shell:AppsFolder\\{what}") };
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(t), None, None, SW_SHOWNORMAL);
    }
}

fn readings(s: &Stats) -> [f32; hist::N] {
    let g = |i: usize| s.gpus.get(i).map_or((0., 0.), |g| (g.util as f32, g.temp as f32));
    [s.cpu, 100. * (1. - s.mem_free / s.mem_total.max(1.)), g(0).0, g(1).0, s.rx + s.tx, s.disk_read + s.disk_write, s.faults, s.cpu_temp, g(0).1, g(1).1]
}
fn flow(h: &Hist, s: &Stats) -> Flow {
    let share = |a: f32, b: f32| if a + b > 0. { a / (a + b) } else { 0.5 };
    Flow {
        net: h.level(hist::NET, s.rx + s.tx),
        net_in: share(s.rx, s.tx),
        disk: h.level(hist::DISK, s.disk_read + s.disk_write),
        reads: share(s.disk_read, s.disk_write),
        page: h.level(hist::FAULT, s.faults),
        threads: s.threads.clone(),
        gpus: s.gpus.iter().map(|g| (g.util as f32 / 100., g.used / g.total.max(0.1))).collect(),
        memory: 1. - s.mem_free / s.mem_total.max(0.1),
        low_memory: s.mem_total > 0. && s.mem_free < 1.,
        links: s.links.clone(),
        hot: [s.cpu_temp > 85., s.gpus.first().is_some_and(|g| g.temp > 82), s.gpus.get(1).is_some_and(|g| g.temp > 82)],
    }
}
fn ink_of(c: &Config) -> Result<Ink> {
    Ink::new(&cfg::dir().join("fonts"), &c.text_font, &c.display_font)
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}
fn collect_later() {
    if let Ok(exe) = std::env::current_exe() {
        // Hidden, and at idle priority.
        let _ = std::process::Command::new(exe).arg("--collect").creation_flags(0x08000000 | 0x40).spawn();
    }
}

/// Stills of the real scene with demo audio and chat. Touches nothing on the desktop.
/// `bare` leaves out panels and readings, which is the block-out the painted plates are made from.
fn shot(dir: &Path, fake: bool, frames: usize, bare: bool) -> Result<()> {
    let (c, p, h, s) = if fake {
        demo::world()
    } else {
        let mut s = Stats::new();
        for _ in 0..8 {
            s.tick();
            std::thread::sleep(Duration::from_millis(400));
        }
        (Config::load(), Plan::load(), Hist::load(), s)
    };
    let ink = ink_of(&c)?;
    let mut l = live::State { obs: true, scene: "Demo scene".into(), mic_muted: Some(false), ..Default::default() };
    let k = Skin::of(&c);
    for (name, streaming) in [("", false), ("-live", true)] {
        l.streaming = streaming;
        if streaming {
            l.chat_joined = true;
            l.timecode = "01:12:40".into();
            l.frames = 261_600;
            l.chat = [("demo_one", "demo message, short"), ("demo_two", "a longer demo message that has to wrap onto a second line to prove that wrapping works"), ("demo_three", "gg")].map(|(a, b)| (a.to_string(), b.to_string())).into();
        }
        for (i, sc) in screens().iter_mut().enumerate() {
            sc.build(&k, &c)?;
            let mut out = Dib::new(sc.rect.right - sc.rect.left, sc.rect.bottom - sc.rect.top)?;
            sc.paint_wall(out.dc);
            if bare {
                let idle = Flow { threads: vec![1.; 24], gpus: vec![(0., 1.); 2], ..Default::default() };
                (0..40).for_each(|_| sc.animate(out.dc, &idle, 0.1, 0.));
                out.save_bmp(&dir.join(format!("block-{i}{name}.bmp"))).ok();
                continue;
            }
            let world = World { s: &s, h: &h, p: &p, l: &l, c: &c, now: cfg::now(), off: plan::utc_offset(), armed: false };
            sc.paint_panels(out.dc, &ink, &world)?;
            let busy = Flow { net: 0.8, net_in: 0.7, disk: 0.6, reads: 0.6, page: 0.6, threads: (0..24).map(|i| 0.1 + 0.7 * ((i * i * 7 % 13) as f32 / 13.)).collect(), gpus: vec![(0.18, 0.2), (0.74, 0.77)], memory: 0.61, low_memory: false, hot: [false; 3], links: [("OpenAI", 6), ("Anthropic", 4), ("Microsoft", 3)].into() };
            (0..90).for_each(|_| sc.animate(out.dc, &busy, 1. / 15., c.motion));
            let demo: Vec<f32> = (0..BARS).map(|i| ((-(i as f32) / 18.).exp() * (0.65 + 0.35 * (i as f32 * 1.7).sin()) + 0.06).clamp(0., 1.)).collect();
            sc.paint_bars(out.dc, &demo, &k)?;
            out.save_bmp(&dir.join(format!("wall-{i}{name}.bmp"))).ok();
            for n in 0..if streaming { 0 } else { frames } {
                sc.animate(out.dc, &busy, 1. / 15., c.motion);
                out.save_bmp(&dir.join(format!("frame-{i}-{n:03}.bmp"))).ok();
            }
        }
    }
    Ok(())
}

fn run(quit: HANDLE, always: bool) -> Result<()> {
    unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: GetModuleHandleW(None)?.into(), lpszClassName: w!("acidrain"), ..Default::default() };
        RegisterClassW(&class);
        let timer = CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)?;
        let keys = MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT;
        let _ = RegisterHotKey(None, 1, keys, b'C' as u32);
        let _ = RegisterHotKey(None, 2, keys, b'A' as u32);
        let mut places = arrange::Saved::new();
        let hook = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(foreground), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);

        let mut c = Config::load();
        let mut k = Skin::of(&c);
        let (mut p, mut h, mut ink, mut stats) = (Plan::load(), Hist::load(), ink_of(&c)?, Stats::new());
        let (shared, tell) = live::spawn(c.twitch.clone());
        let mut sound = audio::Audio::new(BARS);
        let mut list: Vec<Screen> = vec![];
        if c.style_windows {
            style(Some(&c));
        }
        let (mut c_time, mut p_time) = (mtime(&Config::path()), mtime(&Plan::path()));
        let start = Instant::now();
        let (mut next, mut next_collect) = (start, start);
        let (mut beat, mut armed, mut f) = (0u64, None::<Instant>, Flow::default());
        let mut last_frame = Instant::now();
        loop {
            let mut change = None;
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                if m.message == WM_HOTKEY && m.wParam.0 == 2 {
                    places = arrange::toggle(&c, &monitors(), std::mem::take(&mut places));
                } else if m.message == WM_HOTKEY && !c.presets.is_empty() {
                    let at = c.presets.iter().position(|x| x[0] == c.primary && x[1] == c.secondary);
                    change = Some(at.map_or(0, |i| (i + 1) % c.presets.len()));
                }
                DispatchMessageW(&m);
            }
            let now = Instant::now();
            armed = armed.filter(|t| now - *t < Duration::from_secs(4));

            // Reading the button state each pass also clears clicks made elsewhere.
            let main_button = if GetSystemMetrics(SM_SWAPBUTTON) == 0 { VK_LBUTTON } else { VK_RBUTTON };
            let click = GetAsyncKeyState(main_button.0 as i32) & 1 != 0;
            let over = if click { hover(&list) } else { None };
            let mut redraw = false;
            if let (true, Some(a)) = (click, &over) {
                redraw = true;
                match a {
                    Action::Preset(i) => change = Some(*i),
                    Action::Open(w) => open(w),
                    // Going live is public, so it takes two clicks.
                    Action::Stream if armed.take().is_some() => {
                        let on = shared.lock().unwrap().streaming;
                        let _ = tell.send(if on { live::Cmd::Stop } else { live::Cmd::Start });
                    }
                    Action::Stream => armed = Some(now),
                }
            }
            if let Some(x) = change.and_then(|i| c.presets.get(i)).cloned() {
                [c.primary, c.secondary, c.warning] = x;
                c.save();
            }

            let gone = list.is_empty() || list.iter().any(|s| !IsWindow(Some(s.win)).as_bool());
            let repaint = REPAINT.take();
            if now >= next || gone || repaint || redraw {
                let due = now >= next;
                next = now + Duration::from_millis(1000);
                let mut fresh = repaint;
                let t = mtime(&Config::path());
                if t != c_time {
                    c_time = t;
                    let was = c.clone();
                    c = Config::load();
                    k = Skin::of(&c);
                    ink = ink_of(&c)?;
                    fresh = true;
                    if c.style_windows {
                        if (&c.primary, &c.secondary, &c.warning) != (&was.primary, &was.secondary, &was.warning) || !was.style_windows {
                            skin::apply(&c);
                        }
                        style(Some(&c));
                    } else if was.style_windows {
                        style(None);
                    }
                }
                let t = mtime(&Plan::path());
                if t != p_time {
                    p_time = t;
                    p = Plan::load();
                }
                if now >= next_collect {
                    next_collect = now + Duration::from_secs(300);
                    collect_later();
                }
                if gone || (beat % 4 == 0 && monitors() != list.iter().map(|s| s.rect).collect::<Vec<_>>()) {
                    // First run, Explorer restart or display change.
                    list.iter().for_each(|s| drop(DestroyWindow(s.win)));
                    list = screens();
                    if list.is_empty() || list.iter_mut().any(|s| attach(s).map_err(|e| log(&e)).is_err()) {
                        list.iter().for_each(|s| drop(DestroyWindow(s.win)));
                        list.clear();
                        if WaitForSingleObject(quit, 2000) == WAIT_OBJECT_0 {
                            break;
                        }
                        continue;
                    }
                    REPAINT.set(false);
                    fresh = true;
                }
                if !always {
                    find_covered(&mut list);
                }
                // Recording continues while covered, just less often.
                let awake = list.iter().any(|s| !s.covered);
                if due && (awake || beat % 5 == 0) {
                    stats.tick();
                    h.add((cfg::now() / 60.) as u32, readings(&stats));
                    f = flow(&h, &stats);
                }
                if fresh {
                    for s in &mut list {
                        s.build(&k, &c)?;
                    }
                }
                let state = shared.lock().unwrap().clone();
                for s in &mut list {
                    if s.covered && !fresh {
                        continue;
                    }
                    let dc = GetDC(Some(s.win));
                    if fresh {
                        s.paint_wall(dc);
                    }
                    let w = World { s: &stats, h: &h, p: &p, l: &state, c: &c, now: cfg::now(), off: plan::utc_offset(), armed: armed.is_some() };
                    let r = s.paint_panels(dc, &ink, &w);
                    ReleaseDC(Some(s.win), dc);
                    if let Err(e) = r {
                        log(&e); // one bad frame is not worth losing the desktop over
                    }
                }
                if !awake {
                    sound.stop();
                } else if beat % 4 == 0 {
                    sound.follow();
                }
                if due {
                    beat += 1;
                }
            }

            let awake = list.iter().any(|s| !s.covered);
            // Windows' "Animation effects" switch turns off the atmosphere. Readings still move.
            let mut fx = BOOL(1);
            let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut fx as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            let calm = !fx.as_bool();
            let dt = last_frame.elapsed().as_secs_f32().min(0.2);
            last_frame = Instant::now();
            if awake {
                sound.poll();
                for s in list.iter_mut().filter(|s| !s.covered) {
                    let dc = GetDC(Some(s.win));
                    s.animate(dc, &f, dt, if calm { 0. } else { c.motion.clamp(0., 1.) });
                    let r = s.paint_bars(dc, &sound.bars, &k);
                    ReleaseDC(Some(s.win), dc);
                    r?;
                }
                let _ = GdiFlush();
            }
            // A full-screen game on another monitor gets priority.
            let ms: i64 = if !awake { 1000 } else if list.iter().any(|s| s.game) { 120 } else { 62 };
            SetWaitableTimer(timer, &(-(ms * 10_000)), 0, None, None, false)?;
            if MsgWaitForMultipleObjectsEx(Some(&[quit, timer]), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE) == WAIT_OBJECT_0 {
                break;
            }
        }
        style(None);
        let _ = UnhookWinEvent(hook);
        list.iter().for_each(|s| drop(DestroyWindow(s.win)));
        Ok(())
    }
}

fn log(e: &Error) {
    let _ = std::fs::write(cfg::dir().join("acidrain.log"), format!("{e:?}\n"));
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |n: &str| args.iter().any(|a| a == n);
    if has("--collect") {
        return plan::collect();
    }
    if has("--probe") {
        let _ = std::fs::write(cfg::dir().join("probe.txt"), live::probe(&Config::load().twitch));
        return;
    }
    if has("--autostart") || has("--no-autostart") {
        return skin::autostart(has("--autostart"));
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if has("--style") || has("--undo") {
            // Flips the setting. A running instance notices and styles or restores open windows.
            let on = has("--style");
            let mut c = Config::load();
            if on {
                skin::apply(&c);
            } else {
                skin::undo();
            }
            c.style_windows = on;
            return c.save();
        }
        let result = if let Some(i) = args.iter().position(|a| a == "--shot") {
            if let Some(t) = args.iter().position(|a| a == "--at").and_then(|i| args.get(i + 1)).and_then(|s| cfg::parse_time(s)) {
                let _ = cfg::AT.set(t);
            }
            shot(Path::new(args.get(i + 1).map_or(".", |s| s)), has("--demo"), if has("--frames") { 60 } else { 0 }, has("--bare"))
        } else {
            // One instance at a time: ask the old one to leave, then take its place.
            let Ok(quit) = CreateEventW(None, false, false, w!("Local\\acidrain-quit")) else { return };
            let Ok(turn) = CreateMutexW(None, false, w!("Local\\acidrain-turn")) else { return };
            if WaitForSingleObject(turn, 0) == WAIT_TIMEOUT {
                let _ = SetEvent(quit);
                if WaitForSingleObject(turn, 5000) == WAIT_TIMEOUT {
                    return;
                }
            }
            if has("--quit") {
                return;
            }
            let _ = SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS);
            run(quit, has("--always"))
        };
        if let Err(e) = result {
            log(&e);
            std::process::exit(1);
        }
    }
}
