//! What each panel says. Coordinates are local to the widget.
//! Every mark is a reading: nothing here is decoration pretending to be data.
mod usage_panel;
use crate::cfg::{App, Config};
use crate::gfx::*;
use crate::hist::{self, Hist};
use crate::live::State;
use crate::plan::{self, Plan, SPANS};
use crate::sys::Stats;

#[derive(Clone, Copy, PartialEq, Debug, serde::Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Id {
    Clock, Apps, Chat,
    #[serde(rename="usage")] Limits,
    #[serde(rename="alerts")] Act,
    #[serde(rename="github")] Git,
    Machine, Spectrum,
}
impl Id {
    pub fn size(self)->(f32,f32) {
        match self {
            Self::Clock => (700.,330.), Self::Apps => (820.,140.), Self::Chat => (700.,1440.),
            Self::Limits => (980.,520.), Self::Act => (720.,230.), Self::Git => (700.,210.),
            Self::Machine => (440.,700.), Self::Spectrum => (800.,128.),
        }
    }
}
#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    Stream(crate::live::Intent),
    Statistics,
    Open(String),
    Settings,
    Usage(usize),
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
    pub statistics: bool,
    pub usage_page: usize,
    pub group: Option<usize>,
    pub left: bool,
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
    fn edge(&mut self, at: [f32; 4], left: bool) {
        let [x, y, w, h] = at;
        let (from, to) = if left { (x, x + w) } else { (x + w, x) };
        let mid = y + h / 2.;
        self.ops.push(Op::Shade { at, from: (from, mid), to: (to, mid), a: 0.80 });
    }
    fn forecast(&mut self, pts: [(f32, f32); 3], col: u32) {
        for pair in pts.windows(2) {
            let ((x, y), (x1, y1)) = (pair[0], pair[1]);
            let len = (x1 - x).hypot(y1 - y);
            if !len.is_finite() || len <= 0. {
                continue;
            }
            let point = |d: f32| (x + (x1 - x) * d / len, y + (y1 - y) * d / len);
            for i in (0..len.ceil() as usize).step_by(10) {
                let start = i as f32;
                self.ops.push(Op::Line { pts: vec![point(start), point((start + 6.).min(len))], col, w: 2. });
            }
        }
        self.b(pts[0].0 - 1., pts[0].1 - 5., 2., 10., INK);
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

// Outline the gear directly so it works with any configured font.
fn gear(c: &mut Rec, x: f32, y: f32, col: u32) {
    let point = |i: usize, r: f32| {
        let angle = i as f32 * std::f32::consts::TAU / 48.;
        (x + angle.cos() * r, y + angle.sin() * r)
    };
    let outer = (0..=48).map(|i| point(i, [17., 17., 13., 13., 13., 17.][i % 6])).collect();
    c.ops.push(Op::Line { pts: outer, col, w: 2.5 });
    c.ops.push(Op::Line { pts: (0..=48).map(|i| point(i, 5.)).collect(), col: INK, w: 2.5 });
    c.zones.push(([x - 25., y - 25., 50., 50.], Action::Settings));
}

/// The frame and its content share a local coordinate space, including hit zones.
pub fn glass(c: &mut Rec, [_,top,w,h]: [f32;4], title: &str, config: &Config) {
    let h = h+top;
    let accent = Config::color(&config.secondary);
    let hot = Config::color(&config.primary);
    let mut body = std::mem::take(&mut c.ops);
    body.retain(|op| !matches!(op, Op::Shade{..}));
    let shape = vec![(1.,1.),(w-28.,1.),(w-1.,28.),(w-1.,h-1.),(18.,h-1.),(1.,h-18.),(1.,1.)];
    c.ops.push(Op::Area { pts: shape.clone(), col: 0xbc03101b });
    c.ops.push(Op::Area { pts: vec![(2.,2.),(w-28.,2.),(w-2.,28.),(w-2.,top),(2.,top)], col: fade(accent,36) });
    c.ops.push(Op::Area { pts: vec![(2.,top),(w*0.73,top),(w*0.38,h-2.),(19.,h-2.),(2.,h-19.)], col: 0x0855dfff });
    c.ops.push(Op::Line { pts: shape, col: fade(accent,160), w: 1.6 });
    c.ops.push(Op::Line { pts: vec![(2.,h-19.),(2.,2.),(w*0.47,2.)], col: 0xb7c5f9ff, w: 2. });
    c.b(2.,top,w-4.,1.,fade(accent,120));
    c.b(2.,2.,6.,top-2.,hot);
    for i in 0..5 {
        let x=w-44.-i as f32*10.;
        c.ops.push(Op::Line {pts:vec![(x-6.,29.),(x,15.)],col:fade(accent,210-i*33),w:4.});
    }
    let title = c.fit(title,w-150.,18.,Rail);
    c.t(title,30.,29.,18.,INK,Rail);
    c.b(w-90.,h-3.,88.,2.,accent);
    c.ops.append(&mut body);
}

/// An empty result means the panel is not shown and the wall is visible there.
pub fn draw(id: Id, at: [f32; 4], w: &World, c: &mut Rec) {
    // One accent, for what is ours, and one signal, for what needs a decision
    let (s, warn) = (Config::color(&w.c.secondary), Config::color(&w.c.warning));
    let [x0, y0, pw, ph] = at;
    let (x, r) = (x0 + 34., x0 + pw - 34.);
    match id {
        Id::Spectrum => unreachable!("spectrum has its own audio clock"),
        Id::Clock => {
            let l = w.l;
            c.t(&*w.s.time, x - 6., y0 + 132., 138., INK, Big);
            c.r(&*w.s.date, r, y0 + 84., 20., INK, Rail);
            c.r(&*w.s.uptime, r, y0 + 114., 20., DIM, Rail);
            let stuck = w.s.running.contains("obs64");
            let label = match (l.obs, l.streaming, w.armed) {
                (false, _, _) => if stuck { "Show OBS" } else { "Open OBS" },
                (_, false, false) => "Start streaming",
                (_, false, true) => "Click again to go live",
                (_, true, false) => "End stream",
                (_, true, true) => "Click again to end",
            };
            let (by, bw) = (y0 + 170., c.ink.width(label, 28., Head) + 72.);
            let mut pts = vec![(x, by), (x + bw, by), (x + bw, by + 38.), (x + bw - 20., by + 60.), (x, by + 60.)];
            let active = w.armed || l.streaming;
            if active {
                c.ops.push(Op::Area { pts, col: warn });
            } else {
                pts.push(pts[0]);
                c.ops.push(Op::Line { pts, col: s, w: 2. });
            }
            c.t(label, x + 28., by + 40., 28., if active { 0xFF050507 } else { s }, Head);
            let action = l.intent().map(Action::Stream).unwrap_or_else(|| Action::Open(OBS_APP.into()));
            c.zones.push(([x, by, bw, 60.], action));
            let y = y0 + 268.;
            if l.command_failed && l.obs {
                c.t("OBS command failed", x, y, 24., warn, Text);
            } else if !l.obs {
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
            for a in w.c.apps.iter().filter(|a| a.monitor == w.group.unwrap_or(1)).take(4) {
                if ax + c.ink.width(&a.name, 24., Text) > r - 70. { break; }
                app(c, a, w, ax, y, s);
                ax += c.ink.width(&a.name, 24., Text) + 46.;
            }
            gear(c, r - 20., y - 9., s);
        }
        Id::Chat => {
            if !w.l.streaming || w.c.twitch.is_empty() {
                return;
            }
            c.edge(at,w.left);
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
            let all = &w.p.meters;
            let Some(start) = usage_panel::draw(c, w, at) else { return };
            let shown = all.len().saturating_sub(start).min(5);
            let pitch = if shown > 4 { 78. } else { 96. };
            for (i, m) in all.iter().skip(start).take(shown).enumerate() {
                let y = y0 + 54. + i as f32 * pitch;
                if i > 0 {
                    c.b(x, y - 4., r - x, 1., OFF);
                }
                let name = c.fit(&m.name, 190., 28., Head);
                c.t(name, x, y + 30., 28., INK, Head);
                // Tokens per day, 28 days, on this meter's own scale
                let bx = x + 548.;
                let top = m.tokens.iter().copied().fold(1., f64::max);
                for (d, v) in m.tokens.iter().enumerate().filter(|t| *t.1 > 0.) {
                    let h = (54. * v / top).max(2.) as f32;
                    c.b(bx + d as f32 * 4., y + 66. - h, 2.5, h, if d == 27 { INK } else { fade(s, 0xB0) });
                }
                c.b(bx, y + 66., 111., 1., OFF);
                let main = m.main(w.now).and_then(|v| Some((v, plan::advice(m, v, w.c, w.now, w.off)?)));
                let Some((win, a)) = main else {
                    // No limit to run into: what it has done, and how long it has been quiet
                    let quiet = m.tokens.iter().rev().position(|v| *v > 0.);
                    c.r(plan::short(m.tokens.iter().sum()), x + 340., y + 62., 64., INK, Big);
                    c.t("28d tokens", x, y + 54., 19., DIM, Rail);
                    let head = match quiet {
                        Some(0) => format!("{} today", plan::short(*m.tokens.last().unwrap_or(&0.))),
                        Some(n) => format!("idle {n}d"),
                        None => "idle".into(),
                    };
                    c.r(head, r, y + 32., 26., if quiet == Some(0) { INK } else { DIM }, Head);
                    continue;
                };
                let col = if a.warn { warn } else { s };
                // A limit read long ago says so, right beside the number
                let old = w.now - m.at;
                let period = usage_panel::period;
                let reset = if old > 1800. { format!("{} old", plan::span(old / 3600.)) }
                    else { a.reset_note.replace("extra reset ", "extra ").replace(" days", "d").replace(" min", "m") };
                let note = c.fit(&format!("{} {reset}", period(win)), 202., 19., Rail);
                c.t(note, x, y + 52., 19., if old > 1800. { warn } else { DIM }, Rail);
                if let Some(v) = m.windows.iter().filter(|v| v.resets_at > w.now && v.name != win.name).max_by(|a, b| a.used.total_cmp(&b.used)) {
                    let bad = plan::advice(m, v, w.c, w.now, w.off).is_some_and(|a| a.warn);
                    c.t(format!("{} · {:.0}%", period(v), v.used), x, y + 73., 18., if bad { warn } else { DIM }, Rail);
                }
                c.r("%", x + 340., y + 62., 30., DIM, Big);
                c.r(format!("{:.0}", win.used), x + 312., y + 62., 64., if a.warn { warn } else { INK }, Big);
                // Use since the reset, then where this pace lands
                let (gx, full) = (x + 368., 152.);
                let from = win.resets_at - win.hours * 3600.;
                let to = w.c.announced(&m.id, w.now).unwrap_or(win.resets_at).min(win.resets_at);
                let px = |t: f64| gx + full * ((t - from) / (to - from).max(1.)).clamp(0., 1.) as f32;
                let py = |u: f64| y + 66. - 54. * (u / 100.) as f32;
                let mut line: Vec<(f32, f32)> = std::iter::once((gx, py(0.))).chain(win.seen.iter().filter(|s| s.0 >= from).map(|s| (px(s.0), py(s.1)))).collect();
                line.push((px(w.now), py(win.used)));
                let mut area = line.clone();
                area.extend([(px(w.now), py(0.)), (gx, py(0.))]);
                c.ops.push(Op::Area { pts: area, col: fade(col, 0x40) });
                c.ops.push(Op::Line { pts: line, col, w: 2.5 });
                // The projection bends flat where the allowance runs out.
                let dry = if a.mark >= 100. && a.pace > 0. { w.now + (100. - win.used) / a.pace * 3600. } else { to };
                c.forecast([(px(w.now), py(win.used)), (px(dry.min(to)), py(a.mark)), (px(to), py(a.mark))], fade(col, 0xC0));
                c.b(gx, py(100.), full, 1., OFF);
                c.b(gx, py(0.), full, 1., OFF);
                c.r(&*a.head, r, y + 32., 26., if a.warn { warn } else { INK }, Head);
                let detail = c.fit(&a.detail, 238., 19., Text);
                c.r(detail, r, y + 60., 19., DIM, Text);
            }
            // What it all would cost at API prices, per day
            let y = y0 + 54. + shown as f32 * pitch + 28.;
            let day = |d: usize| all.iter().map(|m| m.usd.get(d).copied().unwrap_or(0.)).sum::<f64>();
            if shown == 0 {
                c.r("no usage yet", r, y0 + 46., 26., DIM, Text);
            } else if (0..28).any(|d| day(d) > 0.) {
                c.b(x, y - 32., r - x, 1., OFF);
                c.t("$/day", x, y, 19., DIM, Rail);
                let mut at = x + 368.;
                for n in SPANS {
                    let v = (28 - n..28).map(day).sum::<f64>() / n as f64;
                    let e = c.t(format!("{n}d"), at, y, 19., DIM, Rail) + 6.;
                    c.t(format!("${}", thousands(v.round() as u32)), e, y, 22., INK, Text);
                    at += 138.;
                }
            }
        }
        Id::Act => {
            let mut v: Vec<(&str, String, bool)> = vec![];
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
            if g.at > 0. && g.opened[1] > g.closed[1] {
                v.push(("Issues", format!("+{} 7d", g.opened[1] - g.closed[1]), g.opened[1] > 2 * g.closed[1]));
            }
            if w.s.gpus.len() > 1 && !w.s.gpus[1].unavailable && w.s.gpus[1].util == 0 && w.s.gpus[1].used < 0.5 {
                v.push(("GPU 1", "idle".into(), false));
            }
            v.sort_by_key(|x| !x.2);
            let mut ax = r + 24.;
            for a in w.c.apps.iter().filter(|a| a.monitor == w.group.unwrap_or(2)).take(3).collect::<Vec<_>>().into_iter().rev() {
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
            if g.at <= 0. {
                return;
            }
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
            c.t(note, e + 14., y0 + 130., 19., if old > 7200. { warn } else { DIM }, Rail);
            let mut cx = c.t(format!("{} open", thousands(g.open)), x, y0 + 176., 24., INK, Text) + 22.;
            for (i, n) in SPANS.iter().enumerate() {
                let net = g.opened[i] as i64 - g.closed[i] as i64;
                let e = c.t(format!("{net:+}"), cx, y0 + 176., 24., if net > 0 { warn } else { s }, Text);
                cx = c.t(format!("{n}d"), e + 6., y0 + 176., 19., DIM, Rail) + 16.;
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
            let visible = |i: usize| !(hist::GPU..=hist::GPU+1).contains(&i) || w.s.gpus.get(i - hist::GPU).is_some_and(|gpu| !gpu.unavailable);
            let mut bottom = y0;
            for (j, (name, i, v, text, note, bad)) in rows.into_iter().filter(|row| visible(row.1)).enumerate() {
                let y = y0 + 44. + j as f32 * 108.;
                let st = w.h.st[i];
                let io = i > hist::GPU + 1;
                c.t(name, x, y, 20., DIM, Rail);
                c.r(note, x + 206., y, 20., if bad { warn } else { DIM }, Text);
                c.r(text, r, y + 4., 34., if bad { warn } else { INK }, Head);
                // Every row shares the same toggle for the extra distribution marks.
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
                    c.b(sx(st.median) + 3., ry - 5., 2., 12., 0xD0FFFFFF);
                    if w.statistics {
                        c.b(sx(st.mean) + 3., ry - 7., 2., 16., 0xB0FFFFFF);
                        c.b(sx(st.mode) + 2., ry - 1., 4., 4., 0xB0FFFFFF);
                    }
                }
                c.b(sx(v) + 1., ry - 8., 6., 18., if bad { warn } else { s });
                bottom = ry + 12.;
            }
            c.zones.push(([x0, y0, pw, bottom - y0], Action::Statistics));
        }
    }
}

fn app(c: &mut Rec, a: &App, w: &World, x: f32, y: f32, on: u32) {
    let up = w.s.running.contains(&a.process);
    c.ops.push(Op::Area { pts: vec![(x - 14., y - 16.), (x - 7., y - 16.), (x - 11., y), (x - 18., y)], col: if up { on } else { 0xFF565B68 } });
    let e = c.t(&*a.name, x, y, 24., if up { INK } else { DIM }, Text);
    c.zones.push(([x - 24., y - 32., e - x + 36., 44.], Action::Open(a.open.clone())));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_usage_windows_and_extra_providers_are_reachable() {
        let (c, mut p, h, s) = crate::demo::world();
        p.meters.push(plan::Meter { name: "Sixth".into(), ..Default::default() });
        let l = State::default();
        let ink = Ink::new(std::path::Path::new("fonts"), &c.text_font, &c.display_font).unwrap();
        let mut w = World { s: &s, h: &h, p: &p, l: &l, c: &c, now: crate::cfg::now(), off: 0, armed: false, statistics: false, usage_page: 0, group: None, left: false };
        for (page, expected) in [(0, &["OpenCode", "5h", "7d", "30d"][..]), (1, &["Sixth"][..]), (2, &["Usage forecast"][..])] {
            w.usage_page = page;
            let mut rec = Rec { ink: &ink, ops: vec![], zones: vec![] };
            draw(Id::Limits, [1580.,0.,980.,520.], &w, &mut rec);
            for label in expected {
                assert!(rec.ops.iter().any(|op| matches!(op, Op::Text {s,..} if s == label)), "{label}");
            }
            assert!(rec.zones.iter().any(|(_, action)| *action == Action::Settings));
            assert!(rec.zones.iter().any(|(_, action)| *action == Action::Usage(page + 1)));
        }
    }

    #[test]
    fn absent_metrics_have_no_fake_zero_or_click_target() {
        let (c, _, h, mut s) = crate::demo::world();
        let p = Plan::default();
        let l = State::default();
        s.gpus.truncate(1);
        s.gpus[0].util = 0;
        let ink = Ink::new(std::path::Path::new("fonts"), &c.text_font, &c.display_font).unwrap();
        let w = World { s: &s, h: &h, p: &p, l: &l, c: &c, now: crate::cfg::now(), off: 0, armed: false, statistics: false, usage_page: 0, group: None, left: false };
        let mut rec = Rec { ink: &ink, ops: vec![], zones: vec![] };
        draw(Id::Git, [1860.,1230.,700.,210.], &w, &mut rec);
        assert!(rec.ops.is_empty() && rec.zones.is_empty());
        draw(Id::Machine, [0.,0.,440.,700.], &w, &mut rec);
        let labels: Vec<_> = rec.ops.iter().filter_map(|op| match op {
            Op::Text {s,..} => Some(s.as_str()),
            _ => None,
        }).collect();
        assert!(labels.contains(&"GPU0") && labels.contains(&"0%") && !labels.contains(&"GPU1"));
        assert_eq!(rec.zones[0].1, Action::Statistics);
    }
}
