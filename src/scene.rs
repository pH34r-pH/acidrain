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
pub const EQ: [f32; 4] = [880., 1225., 800., 134.];
/// The two monitors are deliberately different. Only the equalizer mirrors.
pub fn panels(side: usize) -> &'static [(Id, [f32; 4])] {
    if side == 0 {
        &[(Id::Clock, [170., 96., 640., 330.]), (Id::Apps, [170., 960., 470., 250.]), (Id::Chat, [1790., 150., 660., 1010.])]
    } else {
        &[(Id::Machine, [110., 80., 460., 1100.]), (Id::Limits, [1600., 80., 860., 500.]), (Id::Act, [1740., 620., 720., 250.]), (Id::Git, [1700., 910., 760., 270.])]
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

const INK: u32 = 0xFFF1F3F7;
const DIM: u32 = 0xFFA9AFBE;
const OFF: u32 = 0x26FFFFFF;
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
    /// A dark sheet with one cut corner and a lit spine. The spine carries the panel's state.
    fn sheet(&mut self, [x, y, w, h]: [f32; 4], spine: u32) {
        let cut = 34.;
        self.ops.push(Op::Area { pts: vec![(x, y), (x + w - cut, y), (x + w, y + cut), (x + w, y + h), (x, y + h)], col: 0xB4040408 });
        self.ops.push(Op::Line { pts: vec![(x + w - cut - 90., y + 1.), (x + w - cut, y + 1.), (x + w - 1., y + cut), (x + w - 1., y + cut + 40.)], col: fade(spine, 0x90), w: 2. });
        self.b(x, y, 5., h, spine);
    }
    /// A meter of separate cells. `full` are lit, `next` are half lit.
    fn cells(&mut self, x: f32, y: f32, w: f32, h: f32, n: usize, full: f32, next: f32, col: u32) {
        let pitch = w / n as f32;
        for i in 0..n {
            let at = (i as f32 + 0.5) / n as f32;
            let c = if at <= full { col } else if at <= next { fade(col, 0x60) } else { OFF };
            // Slanted cells read as one moving front instead of a row of boxes.
            let (l, r, k) = (x + i as f32 * pitch, x + (i as f32 + 1.) * pitch - 4., h * 0.28);
            self.ops.push(Op::Area { pts: vec![(l + k, y), (r + k, y), (r, y + h), (l, y + h)], col: c });
        }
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
    let (p, s, warn) = (Config::color(&w.c.primary), Config::color(&w.c.secondary), Config::color(&w.c.warning));
    let [x0, y0, pw, ph] = at;
    let (x, r) = (x0 + 34., x0 + pw - 34.);
    match id {
        Id::Clock => {
            let l = w.l;
            c.sheet(at, if l.streaming { warn } else { p });
            c.t(&*w.s.time, x - 6., y0 + 132., 138., INK, Big);
            c.r(&*w.s.date, r, y0 + 84., 28., INK, Text);
            c.r(&*w.s.uptime, r, y0 + 122., 24., DIM, Text);
            let stuck = w.s.running.contains("obs64");
            let label = match (l.obs, l.streaming, w.armed) {
                (false, _, _) => if stuck { "Show OBS" } else { "Open OBS" },
                (_, false, false) => "Start streaming",
                (_, false, true) => "Click again to go live",
                (_, true, false) => "End stream",
                (_, true, true) => "Click again to end",
            };
            let (by, bw) = (y0 + 170., c.ink.width(label, 28., Head) + 72.);
            let fill = if w.armed || l.streaming { warn } else { p };
            c.ops.push(Op::Area { pts: vec![(x, by), (x + bw, by), (x + bw, by + 38.), (x + bw - 20., by + 60.), (x, by + 60.)], col: fill });
            c.t(label, x + 28., by + 40., 28., 0xFF050507, Head);
            c.zones.push(([x, by, bw, 60.], if l.obs { Action::Stream } else { Action::Open(OBS_APP.into()) }));
            let y = y0 + 268.;
            if !l.obs {
                c.t(if stuck { "OBS is open but not answering" } else { "OBS is closed" }, x, y, 26., if stuck { warn } else { DIM }, Text);
            } else {
                let e = c.t(if l.streaming { format!("Live {}", l.timecode) } else { "OBS ready".into() }, x, y, 26., if l.streaming { warn } else { INK }, Text);
                if let Some(m) = l.mic_muted {
                    c.t(if m { "Mic muted" } else { "Mic live" }, e + 28., y, 26., if m { warn } else { DIM }, Text);
                }
                let line = if l.streaming { format!("{} of {} frames dropped", thousands(l.dropped as u32), thousands(l.frames as u32)) } else { format!("Scene: {}", l.scene) };
                let line = c.fit(&line, pw - 68., 24., Text);
                c.t(line, x, y + 34., 24., DIM, Text);
            }
        }
        Id::Apps => {
            c.sheet(at, fade(s, 0xB0));
            for (i, a) in w.c.apps.iter().filter(|a| a.monitor == 1).take(3).enumerate() {
                app(c, a, w, x, y0 + 50. + i as f32 * 46., s);
            }
            for (i, k) in w.c.presets.iter().take(6).enumerate() {
                let (sx, sy) = (x + i as f32 * 66., y0 + ph - 62.);
                let on = k[0] == w.c.primary && k[1] == w.c.secondary;
                let h = if on { 36. } else { 24. };
                c.ops.push(Op::Area { pts: vec![(sx + 8., sy), (sx + 30., sy), (sx + 22., sy + h), (sx, sy + h)], col: Config::color(&k[0]) });
                c.ops.push(Op::Area { pts: vec![(sx + 32., sy), (sx + 54., sy), (sx + 46., sy + h), (sx + 24., sy + h)], col: Config::color(&k[1]) });
                c.zones.push(([sx - 4., sy - 12., 64., 60.], Action::Preset(i)));
            }
        }
        Id::Chat => {
            if !w.l.streaming || w.c.twitch.is_empty() {
                return;
            }
            c.sheet(at, s);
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
            c.sheet(at, lead.as_ref().map_or(fade(p, 0x80), |a| if a.2.warn { warn } else { p }));
            match &lead {
                Some((m, win, a)) => {
                    let e = c.t(&*m.name, x, y0 + 50., 30., INK, Head);
                    c.t(&*win.name, e + 12., y0 + 50., 26., DIM, Text);
                    c.r(&*a.reset_note, r - 24., y0 + 50., 26., DIM, Text);
                    let e = c.t(format!("{:.0}", win.used), x - 8., y0 + 196., 178., INK, Big);
                    c.t("%", e + 8., y0 + 196., 64., DIM, Big);
                    let head = c.fit(&a.head, 480., 36., Head);
                    c.r(head, r, y0 + 144., 36., if a.warn { warn } else { INK }, Head);
                    c.r(&*a.detail, r, y0 + 186., 26., DIM, Text);
                    c.cells(x, y0 + 222., pw - 78., 40., 50, win.used as f32 / 100., a.mark as f32 / 100., if a.warn { warn } else { p });
                    c.t(&*a.mark_note, x, y0 + 298., 23., DIM, Text);
                }
                None => {
                    c.t("Limits", x, y0 + 50., 30., INK, Head);
                    c.t("No limit reading yet", x, y0 + 150., 36., INK, Head);
                    c.t("Codex logs one each time it is used", x, y0 + 190., 26., DIM, Text);
                }
            }
            // Everything else that is metered: limits as cells, unlimited things as today's tokens
            let is_lead = |m: &plan::Meter, n: &str| lead.as_ref().is_some_and(|l| l.0.id == m.id && l.1.name == n);
            let mut rows: Vec<(String, Option<f32>, String, bool)> = vec![];
            for m in &w.p.meters {
                for v in m.windows.iter().filter(|v| v.resets_at > w.now && !is_lead(m, &v.name)) {
                    let warn = plan::advice(m, v, w.c, w.now, w.off).is_some_and(|a| a.warn);
                    rows.push((format!("{} {}", m.name, v.name), Some(v.used as f32 / 100.), format!("{:.0}%", v.used), warn));
                }
                if m.windows.is_empty() {
                    let t = m.tokens.iter().sum::<f64>();
                    let t = if t >= 1e6 { format!("{:.1}M", t / 1e6) } else { format!("{:.0}K", t / 1e3) };
                    rows.push((m.name.clone(), None, format!("{t} tokens, 28d"), false));
                }
            }
            rows.sort_by(|a, b| b.3.cmp(&a.3).then(b.1.partial_cmp(&a.1).unwrap()));
            c.t("Also metered", x, y0 + 366., 28., INK, Head);
            for (i, (name, used, text, bad)) in rows.iter().take(3).enumerate() {
                let y = y0 + 404. + i as f32 * 33.;
                let ink = if *bad { warn } else { INK };
                match used {
                    Some(u) => {
                        let name = c.fit(name, 180., 23., Text);
                        c.t(name, x, y, 23., DIM, Text);
                        c.cells(x + 190., y - 18., 110., 19., 10, *u, 0., if *bad { warn } else { s });
                        c.r(&**text, x + 368., y, 24., ink, Text);
                    }
                    None => {
                        c.t(&**name, x, y, 23., DIM, Text);
                        c.r(&**text, x + 368., y, 23., ink, Text);
                    }
                }
            }
            if rows.is_empty() {
                c.t("Nothing else reports yet", x, y0 + 404., 23., DIM, Text);
            }
            // Burn rate: one bar per span, split by who gets paid, in the order listed
            let tones = [p, s, 0xFFE8EAF0, fade(p, 0x90), fade(s, 0x90)];
            let paid: Vec<_> = w.p.meters.iter().filter(|m| m.usd.iter().any(|v| *v > 0.)).take(5).collect();
            let bx = x0 + 440.;
            let mut e = c.t("Burn per day", bx, y0 + 366., 28., INK, Head) + 12.;
            for (m, col) in paid.iter().zip(tones) {
                if e + c.ink.width(&m.name, 23., Text) + 14. <= r {
                    e = c.t(&*m.name, e + 14., y0 + 366., 23., col, Text);
                }
            }
            let avg = |v: &[f64], n: usize| (v.iter().rev().take(n).sum::<f64>() / n as f64) as f32;
            let top = SPANS.iter().map(|n| paid.iter().map(|m| avg(&m.usd, *n)).sum::<f32>()).fold(1., f32::max);
            for (i, n) in SPANS.into_iter().enumerate() {
                let y = y0 + 398. + i as f32 * 25.;
                c.r(format!("{n}d"), bx + 42., y, 22., DIM, Text);
                let (mut at, mut sum) = (bx + 56., 0.);
                for (m, col) in paid.iter().zip(tones) {
                    let v = avg(&m.usd, n);
                    let wide = (r - bx - 150.) * v / top;
                    c.b(at, y - 14., (wide - 2.).max(0.), 13., col);
                    at += wide;
                    sum += v;
                }
                c.r(format!("${}", thousands(sum.round() as u32)), r, y, 24., INK, Text);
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
                let who = w.s.top_mem.iter().find(|m| m.0 != "Memory Compression").map_or(String::new(), |m| format!(", {} holds {}", m.0, gb(m.1)));
                v.push(("Memory", format!("{} free{who}", gb(w.s.mem_free)), true));
            }
            for (i, g) in w.s.gpus.iter().enumerate().filter(|g| g.1.temp > 82) {
                v.push(("Heat", format!("GPU {i} at {}\u{b0}C, {} W", g.temp, g.watts), true));
            }
            if w.s.cpu_temp > 85. {
                v.push(("Heat", format!("CPU at {:.0}\u{b0}C", w.s.cpu_temp), true));
            }
            for d in w.s.disks.iter().filter(|d| d.pct > 0.95) {
                v.push(("Disk", format!("{} has {:.0} GB left", d.name, d.free), true));
            }
            let g = &w.p.git;
            if g.opened[1] > g.closed[1] {
                v.push(("Issues", format!("{} opened, {} closed in 7 days", g.opened[1], g.closed[1]), g.opened[1] > 2 * g.closed[1]));
            }
            if w.s.gpus.len() > 1 && w.s.gpus[1].util == 0 && w.s.gpus[1].used < 0.5 {
                v.push(("GPU 1", format!("idle, {:.0} GB free for a job", w.s.gpus[1].total), false));
            }
            v.sort_by_key(|x| !x.2);
            let hot = v.iter().any(|x| x.2);
            c.sheet(at, if hot { warn } else { fade(s, 0xB0) });
            c.t(if v.is_empty() { "Nothing needs you" } else { "Act on" }, x, y0 + 48., 30., INK, Head);
            let mut ax = r - 20.;
            for a in w.c.apps.iter().filter(|a| a.monitor == 2).take(3).collect::<Vec<_>>().into_iter().rev() {
                ax -= c.ink.width(&a.name, 24., Text) + 48.;
                app(c, a, w, ax + 24., y0 + 48., s);
            }
            for (i, (k, t, bad)) in v.into_iter().take(4).enumerate() {
                let y = y0 + 98. + i as f32 * 42.;
                c.b(x, y - 21., 6., 26., if bad { warn } else { s });
                c.t(k, x + 20., y, 26., if bad { warn } else { s }, Bold);
                let t = c.fit(&t, pw - 68. - 134., 26., Text);
                c.t(t, x + 134., y, 26., INK, Text);
            }
        }
        Id::Git => {
            c.sheet(at, fade(s, 0xB0));
            let g = &w.p.git;
            let e = c.t(thousands(g.contributions_year), x - 3., y0 + 82., 72., INK, Big);
            c.t("GitHub contributions", e + 20., y0 + 50., 24., DIM, Text);
            c.t(if g.private_year > 0 { format!("this year, {} private", thousands(g.private_year)) } else { "this year".into() }, e + 20., y0 + 82., 24., DIM, Text);
            // 28 days as stacks of blocks, the newest three in the primary color
            let top = g.days.iter().max().copied().unwrap_or(1).max(1) as f32;
            for (i, n) in g.days.iter().enumerate() {
                let k = if *n == 0 { 0 } else { ((*n as f32 / top).sqrt() * 8.).ceil() as usize };
                for j in 0..8 {
                    let col = if j >= k { 0x12FFFFFF } else if i + 3 >= g.days.len() { p } else { s };
                    c.b(x + i as f32 * 24.7, y0 + 172. - j as f32 * 9., 20., 6., col);
                }
            }
            // Issues: the net is what matters, the parts explain it
            for (i, n) in SPANS.iter().enumerate() {
                let (cx, net) = (x + i as f32 * 134., g.opened[i] as i64 - g.closed[i] as i64);
                let e = c.t(format!("{net:+}"), cx, y0 + 216., 30., if net > 0 { warn } else { s }, Head);
                c.t(format!("{n}d"), e + 8., y0 + 216., 22., DIM, Text);
                c.t(format!("{} in, {} out", g.opened[i], g.closed[i]), cx, y0 + 244., 20., DIM, Text);
            }
            c.r(thousands(g.open), r, y0 + 216., 30., INK, Head);
            c.r("open issues", r, y0 + 244., 20., DIM, Text);
            c.zones.push((at, Action::Open("https://github.com/issues".into())));
        }
        Id::Machine => {
            c.sheet(at, if low_memory(w.s) { warn } else { p });
            c.t("Machine", x, y0 + 50., 30., INK, Head);
            let have = w.h.rows.len();
            c.r(if have < 1380 { format!("{} of 24h", plan::span(have as f64 / 60.)) } else { "24 hours".into() }, r - 20., y0 + 50., 23., DIM, Text);
            let g = |i: usize| w.s.gpus.get(i).cloned().unwrap_or_default();
            let (g0, g1) = (g(0), g(1));
            let mem = 100. * (1. - w.s.mem_free / w.s.mem_total.max(1.));
            let deg = |t: f32| if t > 0. { format!("{t:.0}\u{b0}C") } else { String::new() };
            let pct = |v: f32| format!("{v:.0}%");
            let rows: [(&str, usize, f32, String, String, bool); 6] = [
                ("CPU", hist::CPU, w.s.cpu, pct(w.s.cpu), deg(w.s.cpu_temp), w.s.cpu_temp > 85.),
                ("Memory", hist::MEM, mem, pct(mem), format!("{} free", gb(w.s.mem_free)), low_memory(w.s)),
                ("GPU 0", hist::GPU, g0.util as f32, pct(g0.util as f32), deg(g0.temp as f32), g0.temp > 82),
                ("GPU 1", hist::GPU + 1, g1.util as f32, pct(g1.util as f32), deg(g1.temp as f32), g1.temp > 82),
                ("Network", hist::NET, w.s.rx + w.s.tx, rate(w.s.rx + w.s.tx), String::new(), false),
                ("Disk", hist::DISK, w.s.disk_read + w.s.disk_write, rate(w.s.disk_read + w.s.disk_write), String::new(), false),
            ];
            let full = pw - 68.;
            for (j, (name, i, v, text, note, bad)) in rows.into_iter().enumerate() {
                let y = y0 + 84. + j as f32 * 163.;
                let hot = if bad { warn } else { p };
                let st = w.h.st[i];
                let io = i > hist::GPU + 1;
                // The day's shape, beside the number so neither hides the other
                let (tx, tw) = (x + 206., full - 206.);
                let (lo, hi) = if io { (0., hist::scale(i, st.max.max(v)).max(0.1)) } else { (0., 100.) };
                let py = |v: f32| y + 88. - 50. * ((hist::scale(i, v) - lo) / (hi - lo)).clamp(0., 1.);
                let ser = w.h.series(i);
                for run in ser.iter().enumerate().collect::<Vec<_>>().split(|p| p.1.is_none()).filter(|r| r.len() > 1) {
                    let pts: Vec<_> = run.iter().map(|(k, v)| (tx + tw * *k as f32 / 95., py(v.unwrap()))).collect();
                    let mut a = pts.clone();
                    a.push((pts[pts.len() - 1].0, y + 88.));
                    a.push((pts[0].0, y + 88.));
                    c.ops.push(Op::Area { pts: a, col: fade(s, 0x2C) });
                    c.ops.push(Op::Line { pts, col: fade(s, 0x90), w: 1.5 });
                }
                c.t(name, x, y + 24., 24., DIM, Text);
                c.r(note, r, y + 24., 24., if bad { warn } else { DIM }, Text);
                c.t(text, x - 2., y + 78., 46., if bad { warn } else { INK }, Big);
                // Today's range, with ghosts of the usual values and a block for now
                let (a, b) = (hist::scale(i, st.min), hist::scale(i, st.max));
                let sx = |v: f32| x + (full - 14.) * if b - a > 1e-3 { ((hist::scale(i, v) - a) / (b - a)).clamp(0., 1.) } else { 0.5 };
                let ry = y + 108.;
                c.b(x, ry, full, 4., 0x30FFFFFF);
                if have > 0 {
                    c.b(sx(st.mean) + 5., ry - 9., 3., 22., 0xC8FFFFFF);
                    c.b(sx(st.median) + 5., ry - 5., 3., 14., 0xC8FFFFFF);
                    c.b(sx(st.mode) + 3., ry - 1., 7., 6., 0xC8FFFFFF);
                    let word = |v: f32| if io { rate(v) } else { pct(v) };
                    c.t(word(st.min), x, ry + 27., 19., DIM, Text);
                    c.r(word(st.max), r, ry + 27., 19., DIM, Text);
                }
                let nx = sx(v);
                c.ops.push(Op::Area { pts: vec![(nx + 5., ry - 11.), (nx + 14., ry - 11.), (nx + 9., ry + 15.), (nx, ry + 15.)], col: hot });
            }
            c.t("Tall tick mean, short median, dot mode", x, y0 + ph - 18., 19., DIM, Text);
        }
    }
}

fn app(c: &mut Rec, a: &App, w: &World, x: f32, y: f32, on: u32) {
    let up = w.s.running.contains(&a.process);
    c.ops.push(Op::Area { pts: vec![(x - 14., y - 16.), (x - 7., y - 16.), (x - 11., y), (x - 18., y)], col: if up { on } else { 0xFF565B68 } });
    let e = c.t(&*a.name, x, y, 24., if up { INK } else { DIM }, Text);
    c.zones.push(([x - 24., y - 32., e - x + 36., 44.], Action::Open(a.open.clone())));
}
