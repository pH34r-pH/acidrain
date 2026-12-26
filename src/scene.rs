//! What each panel says. Coordinates are a 2560x1440 design space per monitor.
//! Every mark is a reading: nothing here is decoration pretending to be data.
use crate::cfg::{App, Config};
use crate::gfx::*;
use crate::hist::{self, Hist};
use crate::live::State;
use crate::plan::{self, Plan, SPANS};
use crate::sys::Stats;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Id {
    Clock,
    Apps,
    Chat,
    Limits,
    Act,
    Git,
    Machine,
}
#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    Stream,
    Open(String),
    Preset(usize),
}
pub const EQ: [f32; 4] = [880., 1312., 800., 128.];
/// The two monitors are deliberately different. Only the equalizer mirrors.
pub fn panels(side: usize) -> &'static [(Id, [f32; 4])] {
    if side == 0 {
        &[(Id::Clock, [0., 0., 700., 330.]), (Id::Apps, [0., 1300., 820., 140.]), (Id::Chat, [1860., 0., 700., 1440.])]
    } else {
        &[(Id::Machine, [0., 0., 440., 700.]), (Id::Limits, [1720., 0., 840., 430.]), (Id::Act, [1840., 430., 720., 230.]), (Id::Git, [1860., 1230., 700., 210.])]
    }
}

pub struct World<'a> {
    pub s: &'a Stats,
    pub h: &'a Hist,
    pub p: &'a Plan,
    pub l: &'a State,
    pub c: &'a Config,
    pub now: f64,
    pub off: i64,
    pub armed: bool,
}
pub struct Rec<'a> {
    pub ink: &'a Ink,
    pub ops: Vec<Op>,
    pub zones: Vec<([f32; 4], Action)>,
}

// Ice ink, steel and a tinted hairline: the dark `instrument` register of the house style
const INK: u32 = 0xFFEDF7FF;
const DIM: u32 = 0xFF9ABBD1;
const OFF: u32 = 0x3D5BBEFF;
use Font::*;

fn fade(c: u32, a: u32) -> u32 {
    c & 0xFFFFFF | a << 24
}

impl Rec<'_> {
    fn t(&mut self, s: impl Into<String>, x: f32, y: f32, size: f32, col: u32, font: Font) -> f32 {
        let s = s.into();
        let w = self.ink.width(&s, size, font);
        self.ops.push(Op::Text { s, x, y, size, col, font, right: false });
        x + w
    }
    fn r(&mut self, s: impl Into<String>, x: f32, y: f32, size: f32, col: u32, font: Font) {
        self.ops.push(Op::Text { s: s.into(), x, y, size, col, font, right: true });
    }
    fn b(&mut self, x: f32, y: f32, w: f32, h: f32, col: u32) {
        self.ops.push(Op::Rect { x, y, w, h, col });
    }
    /// Darkens toward the screen edge the panel sits on, so text reads without a box around it.
    fn edge(&mut self, at: [f32; 4]) {
        let [x, y, w, h] = at;
        let left = x < 1280.;
        let (from, to) = if left { (x, x + w) } else { (x + w, x) };
        let mid = y + h / 2.;
        self.ops.push(Op::Shade { at, from: (from, mid), to: (to, mid), a: 0.80 });
    }
    /// Shortens to fit `w`.
    fn fit(&self, s: &str, w: f32, size: f32, font: Font) -> String {
        if self.ink.width(s, size, font) <= w {
            return s.into();
        }
        let mut c: Vec<char> = s.chars().collect();
        while !c.is_empty() && self.ink.width(&(c.iter().collect::<String>() + "\u{2026}"), size, font) > w {
            c.pop();
        }
        c.iter().collect::<String>().trim_end().to_string() + "\u{2026}"
    }
}

fn thousands(n: u32) -> String {
    let s = n.to_string();
    s.as_bytes().rchunks(3).rev().map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join(",")
}
fn rate(b: f32) -> String {
    match b {
        b if b < 1e6 => format!("{:.0} KB/s", b / 1e3),
        b if b < 1e8 => format!("{:.1} MB/s", b / 1e6),
        b => format!("{:.0} MB/s", b / 1e6),
    }
}
fn gb(v: f32) -> String {
    if v < 1. { format!("{:.0} MB", v * 1024.) } else { format!("{v:.1} GB") }
}
fn low_memory(s: &Stats) -> bool {
    s.mem_total > 0. && s.mem_free < 1.
}

pub const OBS_APP: &str = "{6D809377-6AF0-444B-8957-A3773F02200E}\\obs-studio\\bin\\64bit\\obs64.exe";

/// An empty result means the panel is not shown and the wall is visible there.
pub fn draw(id: Id, at: [f32; 4], w: &World, c: &mut Rec) {
    // One accent, for what is ours, and one signal, for what needs a decision
    let (s, warn) = (Config::color(&w.c.secondary), Config::color(&w.c.warning));
    let [x0, y0, pw, ph] = at;
    let (x, r) = (x0 + 34., x0 + pw - 34.);
    match id {
        Id::Clock => {
            let l = w.l;
            c.t(&*w.s.time, x - 6., y0 + 132., 138., INK, Big);
            c.r(&*w.s.date, r, y0 + 84., 18., INK, Rail);
            c.r(&*w.s.uptime, r, y0 + 114., 18., DIM, Rail);
            let stuck = w.s.running.contains("obs64");
            let label = match (l.obs, l.streaming, w.armed) {
                (false, _, _) => if stuck { "Show OBS" } else { "Open OBS" },
                (_, false, false) => "Start streaming",
                (_, false, true) => "Click again to go live",
                (_, true, false) => "End stream",
                (_, true, true) => "Click again to end",
            };
            let (by, bw) = (y0 + 170., c.ink.width(label, 28., Head) + 72.);
            let fill = if w.armed || l.streaming { warn } else { s };
            c.ops.push(Op::Area { pts: vec![(x, by), (x + bw, by), (x + bw, by + 38.), (x + bw - 20., by + 60.), (x, by + 60.)], col: fill });
            c.t(label, x + 28., by + 40., 28., 0xFF050507, Head);
            c.zones.push(([x, by, bw, 60.], if l.obs { Action::Stream } else { Action::Open(OBS_APP.into()) }));
            let y = y0 + 268.;
            if !l.obs {
                c.t(if stuck { "OBS not answering" } else { "OBS closed" }, x, y, 24., if stuck { warn } else { DIM }, Text);
            } else {
                let mut e = x;
                if l.streaming {
                    e = c.t(&*l.timecode, x, y, 26., warn, Text) + 24.;
                    if l.dropped > 0 {
                        e = c.t(format!("{:.1}% dropped", 100. * l.dropped as f32 / l.frames.max(1) as f32), e, y, 24., DIM, Text) + 24.;
                    }
                }
                if l.mic_muted == Some(true) {
                    c.t("mic muted", e, y, 24., warn, Text);
                }
            }
        }
        Id::Apps => {
            let y = y0 + ph - 34.;
            let mut ax = x + 18.;
            for a in w.c.apps.iter().filter(|a| a.monitor == 1).take(4) {
                app(c, a, w, ax, y, s);
                ax += c.ink.width(&a.name, 24., Text) + 46.;
            }
            for (i, k) in w.c.presets.iter().take(6).enumerate() {
                let (sx, sy) = (ax + 10. + i as f32 * 44., y - 17.);
                let on = k[0] == w.c.primary && k[1] == w.c.secondary;
                let a = if on { 0xFF } else { 0x70 };
                c.b(sx, sy, 12., 18., fade(Config::color(&k[0]), a));
                c.b(sx + 14., sy, 12., 18., fade(Config::color(&k[1]), a));
                c.zones.push(([sx - 6., sy - 12., 42., 44.], Action::Preset(i)));
            }
        }
        Id::Chat => {
            if !w.l.streaming || w.c.twitch.is_empty() {
                return;
            }
            c.edge(at);
            c.t(format!("#{}", w.c.twitch), x, y0 + 54., 30., INK, Head);
            c.r(if w.l.chat_joined { "live chat" } else { "connecting" }, r - 20., y0 + 54., 24., DIM, Text);
            // Newest at the bottom, filling upward and dimming with age.
            let mut y = y0 + ph - 34.;
            'all: for (age, (who, msg)) in w.l.chat.iter().rev().enumerate() {
                let ink = fade(INK, 255 - (age as u32 * 9).min(120));
                let mut lines = vec![String::new()];
                let first = pw - 68. - c.ink.width(who, 27., Bold) - 12.;
                for word in msg.split_whitespace() {
                    let room = if lines.len() == 1 { first } else { pw - 68. };
                    let last = lines.last_mut().unwrap();
                    let next = if last.is_empty() { word.to_string() } else { format!("{last} {word}") };
                    if c.ink.width(&next, 27., Text) <= room || last.is_empty() { *last = next } else { lines.push(word.into()) }
                }
                for (i, l) in lines.iter().enumerate().rev() {
                    if y < y0 + 96. {
                        break 'all;
                    }
                    let l = c.fit(l, if i == 0 { first } else { pw - 68. }, 27., Text);
                    if i == 0 {
                        let e = c.t(&**who, x, y, 27., s, Bold);
                        c.t(l, e + 12., y, 27., ink, Text);
                    } else {
                        c.t(l, x, y, 27., ink, Text);
                    }
                    y -= 38.;
                }
                y -= 12.;
            }
        }
        Id::Limits => {
            let lead = w.p.lead(w.c, w.now, w.off);
            match &lead {
                Some((m, win, a)) => {
                    let col = if a.warn { warn } else { s };
                    // A limit read long ago says so, right beside the number
                    let old = w.now - m.at;
                    let name = if old > 1800. { format!("{} {}  {} old", m.name, win.name, plan::span(old / 3600.)) } else { format!("{} {}", m.name, win.name) };
                    c.r(name, r, y0 + 44., 18., if old > 1800. { warn } else { DIM }, Rail);
                    c.r(&*a.reset_note, r, y0 + 72., 18., DIM, Rail);
                    c.r(&*a.head, r, y0 + 128., 32., if a.warn { warn } else { INK }, Head);
                    c.r(&*a.detail, r, y0 + 162., 24., DIM, Text);
                    let e = c.t(format!("{:.0}", win.used), x - 8., y0 + 160., 168., INK, Big);
                    c.t("%", e + 6., y0 + 160., 56., DIM, Big);
                    // Use since the reset, then where this pace lands
                    let from = win.resets_at - win.hours * 3600.;
                    let to = w.c.announced(&m.id, w.now).unwrap_or(win.resets_at).min(win.resets_at);
                    let full = pw - 68.;
                    let px = |t: f64| x + full * ((t - from) / (to - from).max(1.)).clamp(0., 1.) as f32;
                    let py = |u: f64| y0 + 292. - 104. * (u / 100.) as f32;
                    let mut line: Vec<(f32, f32)> = std::iter::once((x, py(0.))).chain(win.seen.iter().filter(|s| s.0 >= from).map(|s| (px(s.0), py(s.1)))).collect();
                    line.push((px(w.now), py(win.used)));
                    let mut area = line.clone();
                    area.extend([(px(w.now), py(0.)), (x, py(0.))]);
                    c.ops.push(Op::Area { pts: area, col: fade(col, 0x40) });
                    c.ops.push(Op::Line { pts: line, col, w: 3. });
                    // The projection bends flat where the allowance runs out.
                    let rate = if to > w.now { (a.mark - win.used) / (to - w.now) } else { 0. };
                    let dry = if a.mark >= 99.5 && a.pace > 0. { w.now + (100. - win.used) / a.pace * 3600. } else { w.now + (a.mark - win.used) / rate.max(1e-9) };
                    c.ops.push(Op::Line { pts: vec![(px(w.now), py(win.used)), (px(dry.min(to)), py(a.mark)), (px(to), py(a.mark))], col: fade(col, 0x90), w: 1.5 });
                    c.b(x, py(100.), full, 1., OFF);
                    c.b(x, py(0.), full, 1., OFF);
                    c.b(px(w.now) - 1., py(100.), 2., 104., fade(INK, 0x50));
                }
                None => {
                    c.r("no limits yet", r, y0 + 46., 26., DIM, Text);
                }
            }
            // Everything else with a limit, one line each: the ones in trouble first
            let is_lead = |m: &plan::Meter, n: &str| lead.as_ref().is_some_and(|l| l.0.id == m.id && l.1.name == n);
            let mut rows: Vec<(String, f32, bool)> = vec![];
            for m in &w.p.meters {
                for v in m.windows.iter().filter(|v| v.resets_at > w.now && !is_lead(m, &v.name)) {
                    let warn = plan::advice(m, v, w.c, w.now, w.off).is_some_and(|a| a.warn);
                    // A window that names its own model says more than the subscription does.
                    let name = if v.name.contains(' ') && !v.name.starts_with(char::is_numeric) { v.name.clone() } else { format!("{} {}", m.name, v.name) };
                    rows.push((name, v.used as f32 / 100., warn));
                }
            }
            rows.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.total_cmp(&a.1)));
            for (i, (name, used, bad)) in rows.iter().take(3).enumerate() {
                let y = y0 + 338. + i as f32 * 34.;
                let name = c.fit(name, 210., 18., Rail);
                c.t(name, x, y, 18., if *bad { warn } else { DIM }, Rail);
                c.b(x + 224., y - 9., 90., 3., OFF);
                c.b(x + 224., y - 9., 90. * used, 3., if *bad { warn } else { s });
            }
            // Burn: 28 days as thin columns, split by who gets paid
            let tones = [s, fade(DIM, 0xD0), fade(s, 0x70), fade(DIM, 0x70), INK];
            let paid: Vec<_> = w.p.meters.iter().filter(|m| m.usd.iter().any(|v| *v > 0.)).take(5).collect();
            let bx = x0 + 400.;
            let day = |d: usize| paid.iter().map(|m| m.usd.get(d).copied().unwrap_or(0.)).sum::<f64>();
            let top = (0..28).map(day).fold(1., f64::max);
            for d in 0..28 {
                let mut y = y0 + 372.;
                for (m, col) in paid.iter().zip(tones) {
                    let h = (m.usd.get(d).copied().unwrap_or(0.) / top * 62.) as f32;
                    y -= h;
                    c.b(bx + d as f32 * (r - bx) / 28., y, 5., h, col);
                }
            }
            let mut at = bx;
            for n in SPANS {
                let v = (28 - n..28).map(day).sum::<f64>() / n as f64;
                let e = c.t(format!("{n}d"), at, y0 + 406., 17., DIM, Rail) + 5.;
                c.t(format!("${}", thousands(v.round() as u32)), e, y0 + 406., 22., INK, Text);
                at += (r - bx) / 4.;
            }
        }
        Id::Act => {
            let mut v: Vec<(&str, String, bool)> = vec![];
            for m in &w.p.meters {
                for win in &m.windows {
                    if let Some(a) = plan::advice(m, win, w.c, w.now, w.off).filter(|a| a.warn) {
                        v.push((&m.name, a.head, true));
                    }
                }
            }
            if low_memory(w.s) {
                let who = w.s.top_mem.iter().find(|m| m.0 != "Memory Compression").map_or(String::new(), |m| format!("   {} {}", m.0, gb(m.1)));
                v.push(("RAM", format!("{}{who}", gb(w.s.mem_free)), true));
            }
            for (i, g) in w.s.gpus.iter().enumerate().filter(|g| g.1.temp > 82) {
                v.push(("Heat", format!("GPU {i} at {}\u{b0}C, {} W", g.temp, g.watts), true));
            }
            if w.s.cpu_temp > 85. {
                v.push(("Heat", format!("CPU at {:.0}\u{b0}C", w.s.cpu_temp), true));
            }
            for d in w.s.disks.iter().filter(|d| d.pct > 0.95) {
                v.push((&d.name, format!("{:.0} GB", d.free), true));
            }
            let g = &w.p.git;
            if g.opened[1] > g.closed[1] {
                v.push(("Issues", format!("+{} 7d", g.opened[1] - g.closed[1]), g.opened[1] > 2 * g.closed[1]));
            }
            if w.s.gpus.len() > 1 && w.s.gpus[1].util == 0 && w.s.gpus[1].used < 0.5 {
                v.push(("GPU 1", "idle".into(), false));
            }
            v.sort_by_key(|x| !x.2);
            let mut ax = r + 24.;
            for a in w.c.apps.iter().filter(|a| a.monitor == 2).take(3).collect::<Vec<_>>().into_iter().rev() {
                ax -= c.ink.width(&a.name, 24., Text) + 48.;
                app(c, a, w, ax + 24., y0 + 48., s);
            }
            // Right-aligned, so the column hugs the screen edge
            for (i, (k, t, bad)) in v.into_iter().take(4).enumerate() {
                let y = y0 + 92. + i as f32 * 38.;
                let t = c.fit(&t, 420., 26., Text);
                c.r(&*t, r, y, 26., INK, Text);
                let w = c.ink.width(&t, 26., Text);
                c.r(k, r - w - 14., y, 26., if bad { warn } else { s }, Bold);
            }
        }
        Id::Git => {
            let g = &w.p.git;
            // 28 days, newest on the right
            let top = g.days.iter().max().copied().unwrap_or(1).max(1) as f32;
            let step = (pw - 68.) / 28.;
            for (i, n) in g.days.iter().enumerate() {
                let h = ((*n as f32 / top).sqrt() * 54.).max(2.);
                c.b(x + i as f32 * step, y0 + 72. - h, step * 0.42, h, if i + 1 == g.days.len() { INK } else { s });
            }
            let e = c.t(thousands(g.contributions_year), x - 2., y0 + 132., 50., INK, Big);
            let old = w.now - g.at;
            let note = if old > 7200. { format!("{} old", plan::span(old / 3600.)) } else { format!("+{} today", g.days.last().unwrap_or(&0)) };
            c.t(note, e + 14., y0 + 130., 18., if old > 7200. { warn } else { DIM }, Rail);
            let mut cx = c.t(format!("{} open", thousands(g.open)), x, y0 + 176., 24., INK, Text) + 22.;
            for (i, n) in SPANS.iter().enumerate() {
                let net = g.opened[i] as i64 - g.closed[i] as i64;
                let e = c.t(format!("{net:+}"), cx, y0 + 176., 24., if net > 0 { warn } else { s }, Text);
                cx = c.t(format!("{n}d"), e + 6., y0 + 176., 17., DIM, Rail) + 16.;
            }
            c.zones.push((at, Action::Open("https://github.com/issues".into())));
        }
        Id::Machine => {
            let have = w.h.rows.len();
            let g = |i: usize| w.s.gpus.get(i).cloned().unwrap_or_default();
            let (g0, g1) = (g(0), g(1));
            let mem = 100. * (1. - w.s.mem_free / w.s.mem_total.max(1.));
            let deg = |t: f32| if t > 0. { format!("{t:.0}\u{b0}C") } else { String::new() };
            let pct = |v: f32| format!("{v:.0}%");
            let rows: [(&str, usize, f32, String, String, bool); 6] = [
                ("CPU", hist::CPU, w.s.cpu, pct(w.s.cpu), deg(w.s.cpu_temp), w.s.cpu_temp > 85.),
                ("RAM", hist::MEM, mem, pct(mem), gb(w.s.mem_free), low_memory(w.s)),
                ("GPU0", hist::GPU, g0.util as f32, pct(g0.util as f32), deg(g0.temp as f32), g0.temp > 82),
                ("GPU1", hist::GPU + 1, g1.util as f32, pct(g1.util as f32), deg(g1.temp as f32), g1.temp > 82),
                ("NET", hist::NET, w.s.rx + w.s.tx, rate(w.s.rx + w.s.tx), String::new(), false),
                ("DISK", hist::DISK, w.s.disk_read + w.s.disk_write, rate(w.s.disk_read + w.s.disk_write), String::new(), false),
            ];
            let full = pw - 68.;
            for (j, (name, i, v, text, note, bad)) in rows.into_iter().enumerate() {
                let y = y0 + 44. + j as f32 * 108.;
                let st = w.h.st[i];
                let io = i > hist::GPU + 1;
                c.t(name, x, y, 18., DIM, Rail);
                c.r(note, x + 206., y, 20., if bad { warn } else { DIM }, Text);
                c.r(text, r, y + 4., 34., if bad { warn } else { INK }, Head);
                // The last day, over today's range with ghosts of the usual values
                let ry = y + 50.;
                let hi = if io { hist::scale(i, st.max.max(v)).max(0.1) } else { 100. };
                let py = |v: f32| ry - 28. * (hist::scale(i, v) / hi).clamp(0., 1.);
                let ser = w.h.series(i);
                for run in ser.iter().enumerate().collect::<Vec<_>>().split(|p| p.1.is_none()).filter(|r| r.len() > 1) {
                    let mut a: Vec<_> = run.iter().map(|(k, v)| (x + full * *k as f32 / 95., py(v.unwrap()))).collect();
                    let (first, last) = (a[0].0, a[a.len() - 1].0);
                    a.extend([(last, ry), (first, ry)]);
                    c.ops.push(Op::Area { pts: a, col: fade(s, 0x38) });
                }
                let (a, b) = (hist::scale(i, st.min), hist::scale(i, st.max));
                let sx = |v: f32| x + (full - 8.) * if b - a > 1e-3 { ((hist::scale(i, v) - a) / (b - a)).clamp(0., 1.) } else { 0.5 };
                c.b(x, ry, full, 1.5, 0x40FFFFFF);
                if have > 0 {
                    c.b(sx(st.mean) + 3., ry - 7., 2., 16., 0xB0FFFFFF);
                    c.b(sx(st.median) + 3., ry - 4., 2., 10., 0xB0FFFFFF);
                    c.b(sx(st.mode) + 2., ry - 1., 4., 4., 0xB0FFFFFF);
                }
                c.b(sx(v) + 1., ry - 8., 6., 18., if bad { warn } else { s });
            }
        }
    }
}

fn app(c: &mut Rec, a: &App, w: &World, x: f32, y: f32, on: u32) {
    let up = w.s.running.contains(&a.process);
    c.ops.push(Op::Area { pts: vec![(x - 14., y - 16.), (x - 7., y - 16.), (x - 11., y), (x - 18., y)], col: if up { on } else { 0xFF565B68 } });
    let e = c.t(&*a.name, x, y, 24., if up { INK } else { DIM }, Text);
    c.zones.push(([x - 24., y - 32., e - x + 36., 44.], Action::Open(a.open.clone())));
}
