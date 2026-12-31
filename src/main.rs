//! acidrain: a live desktop that stays out of the way. See README.md.
#![windows_subsystem = "windows"]
mod arrange;
mod ticks;
mod audio;
mod cfg;
mod layout;
mod cube;
mod city;
mod demo;
mod forms;
mod gfx;
mod hist;
mod energy;
mod rates;
mod radeon;
mod hardware;
mod live;
mod plan;
mod scene;
mod services;
mod skin;
mod sys;
mod t3;
mod palette;
mod usage;
mod world;

use cfg::Config;
use layout::{Background, Layout, Placement};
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
    place: Placement,
    title: Option<String>,
    group: Option<usize>,
    dirty: bool,
    ticks: Option<ticks::Overlay>,
    ops: Vec<Op>,
    zones: Vec<([f32; 4], Action)>,
}
struct Screen {
    background: Background,
    equalizer: Option<(Px, bool)>,
    skip: Vec<Px>,
    rect: RECT,
    work: RECT,
    spectrum: Option<Dib>,
    win: HWND,
    wall: Option<Wall>,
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

enum Wall {
    City(Box<City>),
    Cube(Box<cube::Chamber>),
}
impl Wall {
    fn tint(&self, d: &mut Dib, r: Px) {
        match self {
            Self::City(city) => city.tint(d,r),
            Self::Cube(image) => image.tint(d,r),
        }
    }
}

impl Screen {
    fn arrange(&mut self, display: &layout::Display) {
        self.background = display.background;
        self.equalizer = None;
        self.views.clear();
        self.skip.clear();
        for slot in &display.panels {
            let place = slot.place(self.rect,self.work);
            if slot.panel == Id::Spectrum {
                self.equalizer = Some((place.rect,slot.reverse));
            } else {
                self.views.push(View { id: slot.panel, place, title: slot.title.clone(), group: slot.group, dirty: true, ticks: None, ops: vec![], zones: vec![] });
            }
        }
    }
    fn build(&mut self, k: &Skin, c: &Config, ink: &Ink, bare: bool) -> Result<()> {
        let (w, h) = (self.rect.right - self.rect.left, self.rect.bottom - self.rect.top);
        let colors = Colors { primary: k.primary, secondary: k.secondary, warning: k.warning, house: c.house_colors.clamp(0., 1.) };
        self.wall = Some(match self.background {
            Background::Cube => {
                let mut chamber = cube::render(ink,w,h,colors,
                    self.views.iter().filter(|v| v.title.is_some() && v.id!=Id::Chat).map(|v| v.place.rect))?;
                if let Some(Wall::Cube(previous)) = &self.wall { chamber.resume(previous); }
                Wall::Cube(Box::new(chamber))
            }
            background => {
                let scale = 1440. / h as f32;
                let quiet: Vec<_> = self.views.iter().filter(|v| v.id != Id::Chat).map(|v| {
                    let r = v.place.rect;
                    [r.x, r.y, r.w, r.h].map(|n| n as f32 * scale)
                }).collect();
                let side = usize::from(background == Background::CityRight);
                Wall::City(Box::new(City::new(side,w,h,colors,c.home,&quiet,bare)?))
            }
        });
        Ok(())
    }
    fn clip_panels(&self, dc: HDC) {
        for r in &self.skip {
            unsafe { ExcludeClipRect(dc, r.x, r.y, r.x + r.w, r.y + r.h) };
        }
    }
    /// Keeps wall and particle drawing out from under the visible panels and the bars.
    fn clip(&self, dc: HDC) {
        self.clip_panels(dc);
        if let Some((r, _)) = self.equalizer {
            unsafe {
                ExcludeClipRect(dc, r.x, r.y, r.x + r.w, r.y + r.h);
            }
        }
    }
    fn needs_audio(&self, motion: f32) -> bool {
        !self.covered && (self.equalizer.is_some() || (self.background == Background::Cube && motion > 0.))
    }
    fn animate(&mut self, dc: HDC, f: &Flow, tick: Instant, dt: f32, amount: f32, bars: &[f32]) {
        self.clip(dc);
        match &mut self.wall {
            Some(Wall::City(city)) => city.animate(dc, f, dt, amount, &self.skip),
            Some(Wall::Cube(cube)) if amount > 0. => cube.animate(dc, tick, dt, amount, bars),
            _ => {}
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
        match &self.wall {
            Some(Wall::City(w)) => w.show(dc),
            Some(Wall::Cube(d)) => d.show(dc),
            None => {}
        }
        Self::unclip(dc);
        for v in &mut self.views { v.dirty = !v.ops.is_empty(); }
        self.bars = [-1; BARS];
    }
    fn paint_panels(&mut self, dc: HDC, ink: &Ink, w: &World, glide: bool) -> Result<()> {
        let mut status = Ok(());
        for v in &mut self.views {
            let mut rec = scene::Rec { ink, ops: Vec::with_capacity(v.ops.len()), zones: Vec::with_capacity(v.zones.len()) };
            let left = v.place.rect.x + v.place.rect.w/2 < (self.rect.right-self.rect.left)/2;
            let panel = World { group: v.group, left, ..*w };
            scene::draw(v.id, v.place.content, &panel, &mut rec);
            if let Some(title) = &v.title {
                if !rec.ops.is_empty() { scene::glass(&mut rec, v.place.content, title, w.c); }
            }
            if !v.dirty && rec.ops == v.ops && (glide || !v.ticks.as_ref().is_some_and(|t| t.moving())) {
                v.zones = rec.zones;
                continue;
            }
            let r = v.place.rect;
            let mut d = match Dib::new(r.w, r.h) {
                Ok(d) => d,
                Err(e) => { status = Err(e); continue; }
            };
            if let Some(w) = &self.wall {
                w.tint(&mut d, r);
            }
            if let Err(e) = ink.draw(&mut d, (0., 0.), v.place.scale, &rec.ops) {
                status = Err(e);
                continue;
            }
            let src = d.dc;
            let overlay = if v.id == Id::Machine {
                let previous = if glide { v.ticks.as_ref() } else { None };
                Some(ticks::Overlay::new(d, &rec.ops, v.place.scale, previous, Instant::now()))
            } else { None };
            if let Err(e) = unsafe { BitBlt(dc, r.x, r.y, r.w, r.h, Some(src), 0, 0, SRCCOPY) } {
                // Don't cache an unpresented frame or starve the other panels.
                status = Err(e);
                continue;
            }
            v.ticks = overlay;
            v.zones = rec.zones;
            v.ops = rec.ops;
            v.dirty = false;
        }
        self.skip.clear();
        self.skip.extend(self.views.iter().filter(|v| !v.ops.is_empty()).map(|v| v.place.rect));
        status
    }
    /// Bass meets at the gap between the monitors. Only bars that moved are redrawn.
    fn paint_bars(&mut self, dc: HDC, level: &[f32], c: &Skin) -> Result<()> {
        let Some((a, reverse)) = self.equalizer else {return Ok(())};
        let pitch = a.w as f32 / BARS as f32;
        let bw = ((pitch * 0.38) as i32).max(1);
        if self.spectrum.as_ref().is_none_or(|d| (d.w, d.h) != (bw, a.h)) {
            self.spectrum = Some(Dib::new(bw, a.h)?);
        }
        let d = self.spectrum.as_mut().unwrap();
        for i in 0..BARS {
            let k = if reverse { BARS - 1 - i } else { i };
            let h = (4 + (level[k] * (a.h - 4) as f32) as i32).clamp(1, a.h);
            if h == self.bars[i] {
                continue;
            }
            self.bars[i] = h;
            let r = Px { x: a.x + (i as f32 * pitch) as i32, y: a.y, w: bw, h: a.h };
            if let Some(w) = &self.wall {
                w.tint(d, r);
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
fn work_area(rect: RECT) -> RECT {
    unsafe {
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
            mi.rcWork
        } else {
            rect
        }
    }
}

fn screens(pair: bool, layout: &Layout) -> Vec<Screen> {
    let m = if pair { vec![RECT { right: 2560, bottom: 1440, ..Default::default() }; 2] } else { monitors() };
    let make = |(i, r): (usize, &RECT)| {
        let display = layout.screen(i,m.len());
        let work = if pair { *r } else { work_area(*r) };
        let mut s = Screen { background: display.background, equalizer: None, skip: vec![], rect: *r, work, spectrum: None, win: HWND::default(), wall: None, views: vec![], bars: [-1; BARS], covered: false, game: false };
        s.arrange(display);
        s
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
        WM_DISPLAYCHANGE | WM_DWMCOMPOSITIONCHANGED => {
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
        // A desktop host can exactly cover a single display (also after undocking).
        let mut class = [0u16; 32];
        let len = GetClassNameW(h, &mut class) as usize;
        if matches!(String::from_utf16_lossy(&class[..len]).as_str(), "Progman" | "WorkerW") {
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
            let w = s.work;
            // Explorer's own desktop windows span every monitor, so skip anything larger than one.
            let one = |r: &RECT| r.right - r.left <= (s.rect.right - s.rect.left) + 40;
            let over = |w: RECT| v.iter().any(|r| one(r) && r.left <= w.left && r.top <= w.top && r.right >= w.right && r.bottom >= w.bottom);
            let covered = over(w);
            if s.covered && !covered { REPAINT.set(true); }
            (s.covered, s.game) = (covered, over(s.rect));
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
unsafe extern "system" fn shown(_: HWINEVENTHOOK, _: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object == 0 && child == 0 {
        STYLE.with_borrow(|state| {
            if let Some((c, _)) = state {
                skin::window(h, c, h == GetForegroundWindow());
            }
        });
    }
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
        let hit = s.views.iter().find_map(|v| {
            let (x,y) = v.place.local(p.x-s.rect.left,p.y-s.rect.top);
            v.zones.iter().find(|(z,_)| x>=z[0] && x<z[0]+z[2] && y>=z[1] && y<z[1]+z[3])
        })?;
        let mut n = [0u16; 32];
        let len = GetClassNameW(GetAncestor(WindowFromPoint(p), GA_ROOT), &mut n) as usize;
        matches!(String::from_utf16_lossy(&n[..len]).as_str(), "Progman" | "WorkerW").then(|| hit.1.clone())
    }
}
fn open(what: &str) {
    let t = if what.starts_with("https://") || Path::new(what).is_absolute() { what.into() } else { format!("shell:AppsFolder\\{what}") };
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(t), None, None, SW_SHOWNORMAL);
    }
}

fn readings(s: &Stats) -> [f32; hist::N] {
    let temp = |t: f32| if t > 0. { t } else { -1. };
    let g = |i: usize| s.gpus.get(i).map_or((-1., -1.), |g| (if g.unavailable { -1. } else { g.util as f32 }, temp(g.temp as f32)));
    let watts = |i: usize| if i < 2 + s.gpus.len() { s.energy.watts[i] as f32 } else { -1. };
    [s.cpu, 100. * (1. - s.mem_free / s.mem_total.max(1.)), g(0).0, g(1).0, s.rx + s.tx, s.disk_read + s.disk_write, s.faults, temp(s.cpu_temp), g(0).1, g(1).1,
        watts(0), watts(1), watts(2), watts(3),
        s.radeon.and_then(|r| r.util).map_or(-1., |u| u as f32), s.radeon.and_then(|r| r.temp).unwrap_or(-1.)]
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
fn collect_later() -> std::io::Result<std::process::Child> {
    // Hidden, and at idle priority.
    std::process::Command::new(std::env::current_exe()?).arg("--collect").creation_flags(0x08000000 | 0x40).spawn()
}

fn io_error(e: std::io::Error) -> Error {
    Error::new(E_FAIL, e.to_string())
}

/// Render offscreen. The optional pair is independent of the host display layout.
fn shot(dir: &Path, fake: bool, frames: usize, bare: bool, pair: bool, profile: Option<&str>) -> Result<()> {
    std::fs::create_dir_all(dir).map_err(io_error)?;
    let (c, p, h, s) = if fake {
        demo::world()
    } else if bare {
        (Config::load(), Plan::default(), Hist::default(), Stats::default())
    } else {
        let c = Config::load();
        rates::start(&c.power);
        let mut s = Stats::new();
        for _ in 0..8 {
            s.tick(&c.services);
            std::thread::sleep(Duration::from_millis(400));
        }
        let h = Hist::load();
        energy::sample(&mut s, &h, &c.power, false);
        (c, Plan::load(), h, s)
    };
    let ink = ink_of(&c)?;
    let mut l = live::State { obs: true, scene: "Demo scene".into(), mic_muted: Some(false), ..Default::default() };
    let k = Skin::of(&c);
    let layout = match profile {
        Some(name) => Layout::load(name),
        None if fake || bare => Layout::builtin("classic"),
        None => Layout::load(&c.layout),
    }.map_err(io_error)?;
    let mut list = screens(pair,&layout);
    if list.is_empty() {
        return Err(Error::new(E_FAIL, "No monitors to render"));
    }
    for (name, streaming) in [("", false), ("-live", true)] {
        if bare && streaming { break; }
        l.streaming = streaming;
        if streaming {
            l.chat_joined = true;
            l.timecode = "01:12:40".into();
            l.frames = 261_600;
            l.chat = [("demo_one", "demo message, short"), ("demo_two", "a longer demo message that has to wrap onto a second line to prove that wrapping works"), ("demo_three", "gg")].map(|(a, b)| (a.to_string(), b.to_string())).into();
        }
        for (i, sc) in list.iter_mut().enumerate() {
            sc.build(&k, &c, &ink, bare)?;
            let mut out = Dib::new(sc.rect.right - sc.rect.left, sc.rect.bottom - sc.rect.top)?;
            sc.paint_wall(out.dc);
            if bare {
                let idle = Flow { threads: vec![1.; 24], gpus: vec![(0., 1.); 2], ..Default::default() };
                (0..40).for_each(|_| sc.animate(out.dc, &idle, Instant::now(), 0.1, 0., &[]));
                out.save_bmp(&dir.join(format!("block-{i}{name}.bmp"))).map_err(io_error)?;
                continue;
            }
            let world = World { s: &s, h: &h, p: &p, l: &l, c: &c, now: cfg::now(), off: plan::utc_offset(), armed: false, statistics: false, usage_page: 0, group: None, left: false };
            sc.paint_panels(out.dc, &ink, &world, false)?;
            let busy = Flow { net: 0.8, net_in: 0.7, disk: 0.6, reads: 0.6, page: 0.6, threads: (0..24).map(|i| 0.1 + 0.7 * ((i * i * 7 % 13) as f32 / 13.)).collect(), gpus: vec![(0.18, 0.2), (0.74, 0.77)], memory: 0.61, low_memory: false, hot: [false; 3], links: [("OpenAI", 6), ("Anthropic", 4), ("Microsoft", 3)].into() };
            if sc.background != Background::Cube {
                (0..90).for_each(|_| sc.animate(out.dc, &busy, Instant::now(), 1. / 15., c.motion, &[]));
            }
            let demo: Vec<f32> = (0..BARS).map(|i| ((-(i as f32) / 18.).exp() * (0.65 + 0.35 * (i as f32 * 1.7).sin()) + 0.06).clamp(0., 1.)).collect();
            sc.paint_bars(out.dc, &demo, &k)?;
            out.save_bmp(&dir.join(format!("wall-{i}{name}.bmp"))).map_err(io_error)?;
            for n in 0..if streaming { 0 } else { frames } {
                let envelope = (0.5 + 0.5 * (n as f32 * 0.65).sin()).powi(3);
                let levels = demo.iter().map(|b| b*envelope).collect::<Vec<_>>();
                sc.animate(out.dc, &busy, Instant::now(), 1. / 15., c.motion, &levels);
                out.save_bmp(&dir.join(format!("frame-{i}-{n:03}.bmp"))).map_err(io_error)?;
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
        let _ = RegisterHotKey(None, 3, keys, b'L' as u32);
        let _ = RegisterHotKey(None, 4, keys, b'S' as u32);
        let hook = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(foreground), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);

        let show_hook = SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(shown), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        let mut c = Config::load();
        if let Err(e) = layout::install() { cfg::report(e); }
        let mut layout = Layout::load(&c.layout).unwrap_or_else(|e| {
            cfg::report(format!("Using built-in Classic ({e})"));
            Layout::builtin("classic").expect("embedded Classic layout")
        });
        let profile_time = |name: &str| layout::path(name).ok().and_then(|p| mtime(&p));
        let mut layout_time = profile_time(&c.layout);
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
        let t3 = usage::base().join("userdata");
        let usage_config = || [mtime(&t3.join("settings.json")), mtime(&t3.join("client-settings.json"))];
        let mut settings_time = usage_config();
        let mut collector: Option<std::process::Child> = None;
        let (mut beat, mut confirm, mut f) = (0u64, live::Confirmation::default(), Flow::default());
        let mut statistics = false;
        let mut usage_page = 0;
        let mut picker = palette::Picker::default();
        let mut retry_frame = false;
        let mut retry_build = false;
        let mut last_frame = Instant::now();
        let mut calm = false;
        let mut audio_active = false;
        loop {
            let mut change = false;
            let mut switch = false;
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                if m.message == WM_HOTKEY && m.wParam.0 == 2 {
                    places = arrange::toggle(&c, &monitors(), std::mem::take(&mut places));
                } else if m.message == WM_HOTKEY && m.wParam.0 == 1 {
                    change = true;
                } else if m.message == WM_HOTKEY && m.wParam.0 == 3 {
                    switch = true;
                } else if m.message == WM_HOTKEY && m.wParam.0 == 4 {
                    picker.open(Config::color(&c.primary), Some(c.layout.clone()));
                }
                DispatchMessageW(&m);
            }
            let now = Instant::now();

            // Reading the button state each pass also clears clicks made elsewhere.
            let main_button = if GetSystemMetrics(SM_SWAPBUTTON) == 0 { VK_LBUTTON } else { VK_RBUTTON };
            let click = GetAsyncKeyState(main_button.0 as i32) & 1 != 0;
            let over = if click && !picker.busy() { hover(&list) } else { None };
            let mut redraw = false;
            if let (true, Some(a)) = (click, &over) {
                redraw = true;
                match a {
                    Action::Settings => picker.open(Config::color(&c.primary),Some(c.layout.clone())),
                    Action::Usage(page) => usage_page = *page,
                    Action::Services(page) => stats.services.page = *page,
                    Action::Open(w) => open(w),
                    Action::Statistics => statistics = !statistics,
                    Action::Utility(id) => {
                        let mut power=c.power.clone();
                        power.utility=Some(id.clone());
                        if let Err(e)=c.update(serde_json::json!({"power":power})){
                            cfg::report(format!("Utility change skipped ({e})"));
                        }
                    }
                    Action::Stream(intent) => {
                        if let Some(cmd) = confirm.click(*intent, &shared.lock().unwrap(), now) {
                            let _ = tell.send(cmd);
                        }
                    }
                }
            }
            if switch && !picker.busy() {
                let names = layout::names();
                let at = names.iter().position(|v| *v == c.layout).map_or(0, |i| i+1);
                if let Some(name) = names.iter().cycle().skip(at).take(names.len()).find(|name| Layout::load(name).is_ok()) {
                    match c.update(serde_json::json!({"layout":name})) {
                        Ok(()) => { c_time = None; redraw = true; }
                        Err(e) => cfg::report(e),
                    }
                }
            }
            if change {
                picker.open(Config::color(&c.primary),None);
            }
            let mut sync_theme = false;
            if let Some(patch) = picker.selected() {
                let theme = patch.get("primary").is_some();
                match c.update(patch) {
                    Ok(()) => { c_time = None; redraw = true; sync_theme = theme; }
                    Err(e) => cfg::report(format!("Settings change skipped ({e})")),
                }
            }

            let gone = list.is_empty() || list.iter().any(|s| !IsWindow(Some(s.win)).as_bool());
            let repaint = REPAINT.take();
            if now >= next || gone || repaint || redraw {
                let due = now >= next;
                if due { next = now + Duration::from_millis(1000); }
                let mut fresh = std::mem::take(&mut retry_frame) || repaint;
                let mut rebuild = std::mem::take(&mut retry_build);
                let mut relayout = false;
                let t = mtime(&Config::path());
                if t != c_time {
                    c_time = t;
                    match Config::read() {
                        Err(e) => cfg::report(format!("Keeping last valid config.json ({e})")),
                        Ok(new) => {
                            let was = std::mem::replace(&mut c, new);
                            relayout = c.layout != was.layout;
                            let colors = (&c.primary, &c.secondary, &c.warning) != (&was.primary, &was.secondary, &was.warning);
                            rebuild |= colors || c.house_colors != was.house_colors || c.home != was.home;
                            k = Skin::of(&c);
                            if c.twitch != was.twitch {
                                shared.lock().unwrap().set_channel(&c.twitch);
                            }
                            if c.text_font != was.text_font || c.display_font != was.display_font {
                                ink = ink_of(&c)?;
                                fresh = true;
                            }
                            if c.style_windows {
                                if colors || !was.style_windows || sync_theme {
                                    if let Err(e) = skin::apply_live(&c, &was) { cfg::report(e); }
                                }
                                style(Some(&c));
                            } else if was.style_windows {
                                style(None);
                            }
                        }
                    }
                }
                let time = profile_time(&c.layout);
                if relayout || time != layout_time {
                    layout_time = time;
                    match Layout::load(&c.layout) {
                        Ok(new) => {
                            layout = new;
                            usage_page = 0;
                            let count = list.len();
                            for (i,s) in list.iter_mut().enumerate() { s.arrange(layout.screen(i,count)); }
                            rebuild = true;
                        }
                        Err(e) => cfg::report(format!("Keeping last valid desktop ({e})")),
                    }
                }
                let t = mtime(&Plan::path());
                if t != p_time {
                    p_time = t;
                    p = Plan::load();
                }
                if due {
                    let updated = usage_config();
                    if settings_time != updated {
                        settings_time = updated;
                        next_collect = next_collect.min(now + Duration::from_secs(3));
                    }
                }
                // Keep a settings refresh pending while the previous snapshot is in flight.
                if due && collector.as_mut().is_some_and(|p| !matches!(p.try_wait(), Ok(None))) {
                    collector = None;
                }
                if now >= next_collect && collector.is_none() {
                    collector = collect_later().ok();
                    next_collect = now + Duration::from_secs(if collector.is_some() { 300 } else { 15 });
                }
                if gone || (beat % 4 == 0 && (monitors() != list.iter().map(|s| s.rect).collect::<Vec<_>>()
                    || list.iter().any(|s| work_area(s.rect) != s.work))) {
                    // First run, Explorer restart or display change.
                    list.iter().for_each(|s| drop(DestroyWindow(s.win)));
                    list = screens(false,&layout);
                    if list.is_empty() || list.iter_mut().any(|s| attach(s).map_err(|e| log(&e)).is_err()) {
                        list.iter().for_each(|s| drop(DestroyWindow(s.win)));
                        list.clear();
                        if WaitForSingleObject(quit, 2000) == WAIT_OBJECT_0 {
                            break;
                        }
                        continue;
                    }
                    REPAINT.set(false);
                    rebuild = true;
                }
                if !always {
                    find_covered(&mut list);
                }
                // Recording continues while covered, just less often.
                let awake = list.iter().any(|s| !s.covered);
                if due && (awake || beat % 5 == 0) {
                    let watching = list.iter().any(|s| s.views.iter().any(|v| v.id == Id::Services));
                    stats.tick(if watching { &c.services } else { &[] });
                    energy::sample(&mut stats, &h, &c.power, true);
                    h.add((cfg::now() / 60.) as u32, readings(&stats));
                    if list.iter().any(|s| s.background != Background::Cube && !s.covered) {
                        f = flow(&h, &stats);
                    }
                }
                if rebuild {
                    for s in &mut list {
                        // A failed projection keeps the previous wall alive.
                        if let Err(e) = s.build(&k, &c, &ink, false) {
                            retry_build = true;
                            log(&e);
                        }
                    }
                    if !retry_build {
                        for i in 1..list.len() {
                            let (prior, rest) = list.split_at_mut(i);
                            if let Some(Wall::Cube(cube)) = &mut rest[0].wall {
                                for other in prior {
                                    if let Some(Wall::Cube(prev)) = &mut other.wall {
                                        if cube.share_if_equal(prev) { break; }
                                    }
                                }
                            }
                        }
                    }
                    fresh = true;
                }
                if due {
                    let mut fx = BOOL(1);
                    let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut fx as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
                    calm = !fx.as_bool();
                }
                let state = shared.lock().unwrap().clone();
                let armed = confirm.armed(&state, now);
                for s in &mut list {
                    if s.covered && !fresh {
                        continue;
                    }
                    let dc = GetDC(Some(s.win));
                    if dc.is_invalid() {
                        retry_frame = true;
                        continue;
                    }
                    if fresh {
                        s.paint_wall(dc);
                    }
                    let w = World { s: &stats, h: &h, p: &p, l: &state, c: &c, now: cfg::now(), off: plan::utc_offset(), armed, statistics, usage_page, group: None, left: false };
                    let r = s.paint_panels(dc, &ink, &w, !calm && c.motion > 0. && !s.covered);
                    ReleaseDC(Some(s.win), dc);
                    if let Err(e) = r {
                        retry_frame = true;
                        log(&e);
                    }
                }
                if due { beat += 1; }
                let motion = if calm { 0. } else { c.motion.clamp(0., 1.) };
                let needed = list.iter().any(|s| s.needs_audio(motion));
                if needed && (!audio_active || (due && beat % 4 == 0)) {
                    sound.follow();
                } else if !needed && audio_active {
                    sound.stop();
                }
                audio_active = needed;
            }

            let motion = if calm { 0. } else { c.motion.clamp(0., 1.) };
            let moving = |s: &Screen| s.needs_audio(motion) || (!s.covered && s.background != Background::Cube);
            let awake = list.iter().any(moving);
            let dt = last_frame.elapsed().as_secs_f32().min(0.2);
            last_frame = Instant::now();
            if awake {
                if audio_active { sound.poll(); }
                for s in list.iter_mut().filter(|s| moving(s)) {
                    let dc = GetDC(Some(s.win));
                    if dc.is_invalid() {
                        retry_frame = true;
                        continue;
                    }
                    s.animate(dc, &f, last_frame, dt, motion, &sound.bars);
                    let r = s.views.iter_mut().try_for_each(|v| {
                        if let Some(ticks) = &mut v.ticks {
                            ticks.advance(dc, v.place.rect, last_frame)?;
                        }
                        Ok(())
                    }).and_then(|()| s.paint_bars(dc, &sound.bars, &k));
                    ReleaseDC(Some(s.win), dc);
                    if let Err(e) = r {
                        if !retry_frame { log(&e); }
                        retry_frame = true;
                    }
                }
                let _ = GdiFlush();
            }
            // A full-screen game on another monitor gets priority.
            let ms: i64 = if !awake && list.iter().any(|s| !s.covered) { 100 } else if !awake { 1000 } else if list.iter().any(|s| s.game) { 120 }
                else if list.iter().any(|s| !s.covered && s.background == Background::Cube && motion > 0.) { 40 }
                else { 62 };
            SetWaitableTimer(timer, &(-(ms * 10_000)), 0, None, None, false)?;
            if MsgWaitForMultipleObjectsEx(Some(&[quit, timer]), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE) == WAIT_OBJECT_0 {
                break;
            }
        }
        stats.energy.save();
        style(None);
        let _ = UnhookWinEvent(hook);
        let _ = UnhookWinEvent(show_hook);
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
            let result = Config::init().and_then(|c| {
                if on { skin::apply(&c, &c)?; } else { skin::undo(&c)?; }
                c.update(serde_json::json!({"style_windows":on}))
            });
            if let Err(e) = result {
                cfg::report(format!("Theme operation incomplete ({e})"));
                std::process::exit(1);
            }
            return;
        }
        let profile = args.iter().position(|a| a == "--layout").map(|i| args.get(i+1).map_or("", String::as_str));
        let result = if let Some(i) = args.iter().position(|a| a == "--shot") {
            if let Some(t) = args.iter().position(|a| a == "--at").and_then(|i| args.get(i + 1)).and_then(|s| cfg::parse_time(s)) {
                let _ = cfg::AT.set(t);
            }
            shot(Path::new(args.get(i + 1).map_or(".", |s| s)), has("--demo"), if has("--frames") { 60 } else { 0 }, has("--bare"), has("--pair"), profile)
        } else if let Some(name) = profile {
            Layout::load(name).and_then(|_| Config::init()?.update(serde_json::json!({"layout":name}))).map_err(io_error)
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
            let result = run(quit, has("--always"));
            if result.is_err() { style(None); }
            result
        };
        if let Err(e) = result {
            log(&e);
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod desktop_tests {
    use super::*;
    #[test]
    fn netrunner_uses_audio_without_bars_or_duplicate_telemetry() {
        let layout = Layout::builtin("netrunner").unwrap();
        let mut displays = screens(true, &layout);
        assert_eq!(displays.iter().flat_map(|d| &d.views).filter(|v| v.id == Id::Machine).count(), 1);
        for screen in &mut displays {
            assert!(screen.equalizer.is_none() && screen.needs_audio(1.));
            assert!(!screen.needs_audio(0.));
            screen.covered = true;
            assert!(!screen.needs_audio(1.));
        }
    }
}
