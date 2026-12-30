//! Planning numbers: AI limits and spend, GitHub activity.
//! `collect()` runs in a short-lived second process, so the big log files never sit in the wallpaper's memory.
//! It reads token counts and limit percentages only, not prompts or replies.
use crate::cfg::{self, civil, Config};
use serde::de::{Deserializer, IgnoredAny};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};

pub const SPANS: [usize; 4] = [3, 7, 14, 28];

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Plan {
    pub at: f64,
    pub meters: Vec<Meter>,
    pub git: Git,
    pub report: Option<crate::usage::Report>,
}
/// One subscription, API or local model. Built-in and drop-in meters are the same thing.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Meter {
    pub id: String,
    pub name: String,
    /// The nation in the city that this money or traffic goes to
    pub nation: String,
    pub at: f64,
    pub windows: Vec<Window>,
    /// API-price value and tokens per day, oldest first, 28 days
    pub usd: Vec<f64>,
    pub tokens: Vec<f64>,
}
impl Meter {
    /// Show the earliest projected exhaustion first, then the longest
    /// allowance. Keep the other live windows visible alongside it.
    pub fn main(&self, now: f64) -> Option<&Window> {
        let dry = |w: &Window| {
            let rate = pace(&w.seen, w.resets_at - w.hours * 3600., now).unwrap_or(0.);
            let t = if w.used >= 99.5 { now } else if rate > 0. { now + (100. - w.used) * 3600. / rate } else { f64::INFINITY };
            if t < w.resets_at { t } else { f64::INFINITY }
        };
        self.windows.iter().filter(|w| w.resets_at > now)
            .min_by(|a, b| dry(a).total_cmp(&dry(b)).then_with(|| b.hours.total_cmp(&a.hours)).then_with(|| b.used.total_cmp(&a.used)))
    }
}
/// A limit that refills, such as a 5-hour or weekly allowance.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Window {
    pub name: String,
    /// percent
    pub used: f64,
    pub resets_at: f64,
    /// length of the window
    pub hours: f64,
    /// (time, percent used) readings since it began, kept by acidrain
    pub seen: Vec<(f64, f64)>,
}
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Git {
    pub at: f64,
    pub days: Vec<u32>,
    /// Commits, issues, pull requests and reviews since January 1, private ones included
    pub contributions_year: u32,
    pub private_year: u32,
    pub open: u32,
    pub opened: [u32; 4],
    pub closed: [u32; 4],
}

impl Plan {
    pub fn path() -> PathBuf {
        cfg::dir().join("plan.json")
    }
    pub fn load() -> Plan {
        std::fs::read(Self::path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
}

pub fn utc_offset() -> i64 {
    let (l, u) = unsafe { (GetLocalTime(), GetSystemTime()) };
    let s = |t: windows::Win32::Foundation::SYSTEMTIME| cfg::days_from_civil(t.wYear as i64, t.wMonth as i64, t.wDay as i64) * 1440 + t.wHour as i64 * 60 + t.wMinute as i64;
    // Offsets are whole quarter hours; rounding hides a minute tick between the two calls.
    ((s(l) - s(u)) as f64 / 15.).round() as i64 * 900
}

/// Percent per hour over the last three hours. With less history than that, since the first reading if it is an
/// hour old, and otherwise the average since the window began.
pub fn pace(points: &[(f64, f64)], window_start: f64, now: f64) -> Option<f64> {
    let last = points.last()?;
    let recent = now - 3. * 3600.;
    let (from, base) = match (points.iter().rev().find(|p| p.0 <= recent), points[0]) {
        (Some(p), _) => (recent, p.1),
        (None, first) if window_start < recent && now - first.0 >= 3600. => first,
        _ => (window_start, 0.),
    };
    let hours = (now - from) / 3600.;
    (hours > 0.25).then(|| ((last.1 - base) / hours).max(0.))
}

#[derive(PartialEq, Debug)]
pub struct Advice {
    pub head: String,
    pub detail: String,
    pub warn: bool,
    /// Percent used when the window ends at this pace
    pub mark: f64,
    /// percent per hour
    pub pace: f64,
    pub reset_note: String,
}
/// 9.8M, 4.7B
pub fn short(n: f64) -> String {
    let (v, unit) = [(1e9, "B"), (1e6, "M"), (1e3, "K")].into_iter().find(|u| n >= u.0).map_or((n, ""), |u| (n / u.0, u.1));
    if v < 10. && !unit.is_empty() { format!("{v:.1}{unit}") } else { format!("{v:.0}{unit}") }
}
pub fn span(h: f64) -> String {
    if h < 1. {
        format!("{:.0} min", (h * 60.).max(0.))
    } else if h < 48. {
        format!("{h:.0}h")
    } else {
        format!("{:.1} days", h / 24.)
    }
}
fn clock(t: f64, off: i64) -> String {
    let s = (t as i64 + off).rem_euclid(86400);
    format!("{:02}:{:02}", s / 3600, s / 60 % 60)
}
/// Two opposite goals: make a normal window last, or leave nothing unused before an announced reset.
pub fn advise(used: f64, pace: Option<f64>, official: f64, announced: Option<f64>, now: f64, off: i64) -> Advice {
    let left = (100. - used).max(0.);
    let p = pace.unwrap_or(0.);
    if let Some(t) = announced.filter(|t| *t < official) {
        let h = (t - now) / 3600.;
        let land = (used + p * h).min(100.);
        let unused = 100. - land;
        let need = left / h.max(0.05);
        let (head, warn) = if left <= 0. {
            ("dry".into(), false)
        } else if p > 0. && left / p <= h {
            (format!("dry {}", clock(now + left / p * 3600., off)), false)
        } else if unused < 1. {
            ("on target".into(), false)
        } else {
            (format!("{unused:.0}% unused"), true)
        };
        return Advice {
            head,
            detail: format!("need {need:.1}, running {p:.1}%/h"),
            warn,
            mark: land,
            pace: p,
            reset_note: format!("extra reset {}", span(h)),
        };
    }
    let h = (official - now) / 3600.;
    let dry = if p > 0. { left / p } else { f64::INFINITY };
    let (head, warn) = if left < 0.5 {
        ("dry".into(), true)
    } else if dry < h {
        (format!("dry in {}", span(dry)), true)
    } else {
        ("lasts".into(), false)
    };
    Advice {
        head,
        detail: if left < 0.5 { String::new() } else { format!("safe {:.1}, running {p:.1}%/h", left / h.max(0.05)) },
        warn,
        mark: (used + p * h).min(100.),
        pace: p,
        reset_note: format!("reset {}", span(h)),
    }
}
/// None when the reading is from a window that has ended.
pub fn advice(m: &Meter, w: &Window, c: &Config, now: f64, off: i64) -> Option<Advice> {
    let start = w.resets_at - w.hours * 3600.;
    (w.resets_at > now).then(|| advise(w.used, pace(&w.seen, start, now), w.resets_at, c.announced(&m.id, now), now, off))
}

// ---- collector ----

#[derive(Deserialize)]
struct Cache {
    files: HashMap<String, CacheFile>,
    models: Vec<String>,
}
#[derive(Deserialize)]
struct CacheFile {
    r: Vec<Row>,
}
/// time, model, session, fresh input, cache read, cache write, output, (unused), request id, ...
struct Row {
    t: f64,
    model: usize,
    tok: [f64; 4],
    id: u64,
}
impl<'de> Deserialize<'de> for Row {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Row, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Row;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a usage row")
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut s: A) -> Result<Row, A::Error> {
                let miss = || serde::de::Error::custom("short row");
                let t = s.next_element()?.ok_or_else(miss)?;
                let model = s.next_element()?.ok_or_else(miss)?;
                s.next_element::<IgnoredAny>()?;
                let mut tok = [0.; 4];
                for k in &mut tok {
                    *k = s.next_element::<Option<f64>>()?.flatten().unwrap_or(0.);
                }
                s.next_element::<IgnoredAny>()?;
                let id: Option<String> = s.next_element::<Option<String>>()?.flatten();
                while s.next_element::<IgnoredAny>()?.is_some() {}
                let mut h = std::collections::hash_map::DefaultHasher::new();
                match id {
                    Some(i) => i.hash(&mut h),
                    None => (t as u64, tok.map(|x| x as u64)).hash(&mut h),
                }
                Ok(Row { t, model, tok, id: h.finish() })
            }
        }
        d.deserialize_seq(V)
    }
}
#[derive(Deserialize)]
struct Rates {
    document: HashMap<String, Rate>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Rate {
    input_cost_per_token: Option<f64>,
    cache_read_input_token_cost: Option<f64>,
    cache_creation_input_token_cost: Option<f64>,
    output_cost_per_token: Option<f64>,
}

/// Per provider, value and tokens for each of 28 days.
type Days = HashMap<&'static str, (Vec<f64>, Vec<f64>)>;
fn who(model: &str) -> &'static str {
    if model.starts_with("claude") {
        "claude"
    } else if model.starts_with("gpt") || model.starts_with("codex") {
        "codex"
    } else if model.starts_with("gemini") {
        "antigravity"
    } else {
        "local"
    }
}
fn spend(today: i64, off: i64) -> Option<Days> {
    let t3 = cfg::home().join(".t3/userdata");
    // The cache file name carries a version, so take the newest.
    let file = std::fs::read_dir(&t3).ok()?.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("usage-scan-cache-")).max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())?.path();
    let c: Cache = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    let r: Rates = serde_json::from_slice(&std::fs::read(t3.join("usage-model-rates.json")).ok()?).ok()?;
    let rate = |m: &str| {
        let x = ["", "openai/", "anthropic/", "gemini/"].iter().find_map(|p| r.document.get(&format!("{p}{m}")))?;
        let i = x.input_cost_per_token?;
        Some([i, x.cache_read_input_token_cost.unwrap_or(i), x.cache_creation_input_token_cost.unwrap_or(i), x.output_cost_per_token.unwrap_or(0.)])
    };
    let price: Vec<Option<[f64; 4]>> = c.models.iter().map(|m| rate(m)).collect();
    let (mut seen, mut out) = (HashSet::new(), Days::new());
    for row in c.files.values().flat_map(|f| &f.r) {
        let ago = today - (row.t as i64 / 1000 + off).div_euclid(86400);
        // Forked sessions repeat rows, so each request counts once.
        if !(0..28).contains(&ago) || !seen.insert(row.id) {
            continue;
        }
        let Some(model) = c.models.get(row.model) else { continue };
        let d = out.entry(who(model)).or_insert_with(|| (vec![0.; 28], vec![0.; 28]));
        let day = 27 - ago as usize;
        if let Some(Some(p)) = price.get(row.model) {
            d.0[day] += row.tok.iter().zip(p).map(|(a, b)| a * b).sum::<f64>();
        }
        d.1[day] += row.tok.iter().sum::<f64>();
    }
    // The scan covers sessions outside T3 too, but not every provider, and it can lag. T3's record of each turn
    // fills in. Both count the same work, so each day takes the fuller one, never the sum.
    let mut turns = Days::new();
    for t in crate::t3::turns(&t3.join("statev2.sqlite")).unwrap_or_default() {
        let ago = today - (t.at as i64 + off).div_euclid(86400);
        if !(0..28).contains(&ago) {
            continue;
        }
        let id = match t.driver.as_str() {
            "codex" => "codex",
            "claudeAgent" => "claude",
            "antigravity" => "antigravity",
            _ => "local",
        };
        let d = turns.entry(id).or_insert_with(|| (vec![0.; 28], vec![0.; 28]));
        let day = 27 - ago as usize;
        d.0[day] += rate(&t.model).map_or(0., |p| t.tok.iter().zip(p).map(|(a, b)| a * b).sum::<f64>());
        d.1[day] += t.tok.iter().sum::<f64>();
    }
    for (id, t) in turns {
        let d = out.entry(id).or_insert_with(|| (vec![0.; 28], vec![0.; 28]));
        for i in (0..28).filter(|i| t.1[*i] > d.1[*i]).collect::<Vec<_>>() {
            (d.0[i], d.1[i]) = (t.0[i], t.1[i]);
        }
    }
    Some(out)
}

fn walk(d: &Path, newer: f64, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let Ok(m) = e.metadata() else { continue };
        if m.is_dir() {
            walk(&e.path(), newer, out);
        } else if m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).is_some_and(|t| t.as_secs_f64() > newer) {
            out.push(e.path());
        }
    }
}
#[derive(Default)]
struct CodexLimits {
    // Duration identifies the allowance even when primary and secondary swap.
    samples: HashMap<u32, Vec<(f64, f64, f64)>>,
}

impl CodexLimits {
    fn add(&mut self, line: &str) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { return };
        let l = &v["payload"]["rate_limits"];
        if l["limit_id"].as_str().unwrap_or("codex") != "codex" {
            return;
        }
        let Some(at) = v["timestamp"].as_str().and_then(cfg::parse_time) else { return };
        for p in [&l["primary"], &l["secondary"]] {
            if let (Some(u), Some(r), Some(minutes)) = (p["used_percent"].as_f64(), p["resets_at"].as_f64(), p["window_minutes"].as_f64()) {
                if minutes > 0. {
                    self.samples.entry(minutes as u32).or_default().push((at, u.clamp(0., 100.), r));
                }
            }
        }
    }
    fn finish(mut self, old: Option<&Meter>, now: f64) -> (Vec<Window>, f64) {
        if let Some(m) = old {
            for w in &m.windows {
                let pts = self.samples.entry((w.hours * 60.).round() as u32).or_default();
                pts.extend(w.seen.iter().map(|&(at, used)| (at, used, w.resets_at)));
                if w.seen.is_empty() {
                    pts.push((m.at, w.used, w.resets_at));
                }
            }
        }
        let mut windows = vec![];
        let mut at = f64::INFINITY;
        for (minutes, mut pts) in self.samples {
            pts.sort_by(|a,b| a.0.total_cmp(&b.0).then_with(|| a.2.total_cmp(&b.2)).then_with(|| a.1.total_cmp(&b.1)));
            let Some(&(last, used, resets_at)) = pts.last() else { continue };
            if resets_at <= now || minutes == 0 {
                continue;
            }
            let hours = minutes as f64 / 60.;
            let name = match minutes {
                10080 => "week".into(),
                n if n % 60 == 0 => format!("{} hour", n / 60),
                n => format!("{n} min"),
            };
            let mut seen: Vec<(f64, f64)> = vec![];
            for (t, u, r) in pts {
                // Some logs round the same deadline differently by a second.
                if (r - resets_at).abs() <= 2. && seen.last().is_none_or(|p| p.1 != u) {
                    seen.push((t, u));
                }
            }
            at = at.min(last);
            windows.push(Window { name, hours, used, resets_at, seen });
        }
        windows.sort_by(|a,b| b.hours.total_cmp(&a.hours));
        (windows, if at.is_finite() { at } else { 0. })
    }
}

fn codex(old: Option<&Meter>, now: f64) -> (Vec<Window>, f64) {
    let mut files = vec![];
    walk(&cfg::home().join(".codex/sessions"), now - 86400., &mut files);
    let mut limits = CodexLimits::default();
    for f in files {
        let Ok(mut fh) = std::fs::File::open(&f) else { continue };
        let len = fh.metadata().map_or(0, |m| m.len());
        let _ = fh.seek(SeekFrom::Start(len.saturating_sub(8 << 20)));
        let mut b = vec![];
        let _ = fh.take(9 << 20).read_to_end(&mut b);
        for line in String::from_utf8_lossy(&b).lines().filter(|l| l.contains("\"rate_limits\"")) {
            limits.add(line);
        }
    }
    limits.finish(old, now)
}

/// Claude Code keeps its last reading of the plan's limits in its settings file.
fn claude() -> Option<Meter> {
    claude_limits(&std::fs::read(cfg::home().join(".claude.json")).ok()?)
}
fn claude_limits(json: &[u8]) -> Option<Meter> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct File {
        cached_usage_utilization: serde_json::Value,
    }
    let v = serde_json::from_slice::<File>(json).ok()?.cached_usage_utilization;
    let w = |k: &str, name: &str, hours: f64| {
        let x = &v["utilization"][k];
        let used = x["utilization_precise"].as_f64().or(x["utilization"].as_f64())?;
        Some(Window { name: name.into(), used, resets_at: x["resets_at"].as_str().and_then(cfg::parse_time)?, hours, seen: vec![] })
    };
    Some(Meter { at: v["fetchedAtMs"].as_f64()? / 1000., windows: [w("seven_day", "week", 168.), w("five_hour", "5 hour", 5.)].into_iter().flatten().collect(), ..Default::default() })
}

/// What a drop-in file or command provides. See README, "Add a meter".
#[derive(Deserialize)]
struct DropIn {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    nation: String,
    #[serde(default)]
    at: f64,
    #[serde(default)]
    windows: Vec<Window>,
    /// "2026-12-26": {"usd": 1.5, "tokens": 20000}
    #[serde(default)]
    days: HashMap<String, HashMap<String, f64>>,
}
fn drop_in(json: &[u8], today: i64, now: f64) -> Option<Meter> {
    let d: DropIn = serde_json::from_slice(json).ok()?;
    let mut m = Meter { id: d.id, name: d.name, nation: d.nation, at: if d.at > 0. { d.at } else { now }, windows: d.windows, usd: vec![0.; 28], tokens: vec![0.; 28] };
    for (day, v) in d.days {
        let Some(t) = cfg::parse_time(&format!("{day}T00:00:00Z")) else { continue };
        let ago = today - (t / 86400.) as i64;
        if (0..28).contains(&ago) {
            m.usd[27 - ago as usize] = v.get("usd").copied().unwrap_or(0.);
            m.tokens[27 - ago as usize] = v.get("tokens").copied().unwrap_or(0.);
        }
    }
    Some(m)
}
fn drop_ins(c: &Config, today: i64, now: f64) -> Vec<Meter> {
    let dir = cfg::dir().join("meters");
    let _ = std::fs::create_dir_all(&dir);
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json")).filter_map(|e| std::fs::read(e.path()).ok());
    let commands = c.meters.iter().filter_map(|cmd| output(cmd));
    files.chain(commands).filter_map(|b| drop_in(&b, today, now)).collect()
}
/// What a command prints, or nothing after 30 seconds.
fn output(cmd: &[String]) -> Option<Vec<u8>> {
    timed_output(cmd, std::time::Duration::from_secs(30))
}

pub(crate) fn timed_output(cmd: &[String], timeout: std::time::Duration) -> Option<Vec<u8>> {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let (exe, args) = cmd.split_first()?;
    let mut child = Command::new(exe).args(args).stdin(Stdio::null()).stdout(Stdio::piped())
        .stderr(Stdio::null()).creation_flags(0x08000000).spawn().ok()?;
    let deadline = Instant::now() + timeout;
    let mut out = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut b = vec![];
        let _ = tx.send(out.read_to_end(&mut b).map(|_| b));
    });
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                // A descendant can still own the pipe after the command exits.
                return rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok()?.ok();
            }
            Ok(Some(_)) => return None,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}
/// Quota from Google's own `agy usage`. It asks Google, so it runs at most every 15 minutes.
fn antigravity(old: Option<&Meter>, now: f64) -> Option<Meter> {
    if let Some(m) = old.filter(|m| !m.windows.is_empty() && now - m.at < 900.) {
        return Some(m.clone());
    }
    // A winget install is on PATH only for programs started after it.
    let local = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()).join("Microsoft/WinGet/Packages");
    let found = std::fs::read_dir(local).into_iter().flatten().flatten().find(|e| e.file_name().to_string_lossy().starts_with("Google.AntigravityCLI")).map(|e| e.path().join("agy.exe")).filter(|p| p.exists());
    let exe = found.map_or("agy".into(), |p| p.to_string_lossy().into_owned());
    quota(&output(&[exe, "usage".into(), "--json".into()])?, now)
}
fn quota(json: &[u8], now: f64) -> Option<Meter> {
    let v: serde_json::Value = serde_json::from_slice(json).ok()?;
    let mut windows = vec![];
    for g in v["command"]["data"]["groups"].as_array()? {
        let group = g["name"].as_str()?.split_whitespace().next()?;
        for b in g["buckets"].as_array().into_iter().flatten() {
            // An untouched allowance has no reset time, and nothing to say yet.
            let (Some(left), Some(reset)) = (b["remaining_fraction"].as_f64(), b["reset_time"].as_str().and_then(cfg::parse_time)) else { continue };
            let (name, hours) = if b["window"] == "5h" { ("5 hour", 5.) } else { ("week", 168.) };
            windows.push(Window { name: format!("{group} {name}"), used: (100. * (1. - left)).clamp(0., 100.), resets_at: reset, hours, seen: vec![] });
        }
    }
    Some(Meter { at: now, windows, ..Default::default() })
}
/// Adds or fills in a meter, and carries over earlier readings of the same window so pace can be worked out.
fn merge(all: &mut Vec<Meter>, mut m: Meter, old: &[Meter], now: f64) {
    for w in &mut m.windows {
        let before = old.iter().filter(|o| o.id == m.id).flat_map(|o| &o.windows).find(|o| o.name == w.name && (o.resets_at - w.resets_at).abs() < 3600.);
        if w.seen.is_empty() {
            w.seen = before.map(|b| b.seen.clone()).unwrap_or_default();
            if w.seen.last().is_none_or(|l| w.used > l.1) {
                w.seen.push((if m.at > 0. { m.at } else { now }, w.used));
            }
        }
    }
    match all.iter_mut().find(|x| x.id == m.id) {
        Some(x) => {
            let has = |v: &[f64]| v.iter().any(|v| *v > 0.);
            if !m.windows.is_empty() {
                (x.windows, x.at) = (m.windows, m.at);
            }
            if has(&m.usd) || has(&m.tokens) {
                (x.usd, x.tokens) = (m.usd, m.tokens);
            }
        }
        None => all.push(m),
    }
}

fn gh(args: &[&str]) -> Option<serde_json::Value> {
    let cmd: Vec<String> = std::iter::once("gh").chain(args.iter().copied()).map(String::from).collect();
    serde_json::from_slice(&timed_output(&cmd, std::time::Duration::from_secs(15))?).ok()
}
fn github(now: f64, today: i64) -> Option<Git> {
    let day = |n: i64| {
        let (y, m, d) = civil(today - n);
        format!("{y}-{m:02}-{d:02}")
    };
    let mut q = "query($since:DateTime!){viewer{contributionsCollection{contributionCalendar{weeks{contributionDays{contributionCount}}}}\
                 year:contributionsCollection(from:$since){restrictedContributionsCount contributionCalendar{totalContributions}}}\
                 open:search(query:\"is:issue is:open user:@me\",type:ISSUE,first:0){issueCount}"
        .to_string();
    for n in SPANS {
        for (k, f) in [("o", "created"), ("c", "closed")] {
            q += &format!(" {k}{n}:search(query:\"is:issue user:@me {f}:>={}\",type:ISSUE,first:0){{issueCount}}", day(n as i64 - 1));
        }
    }
    let since = format!("since={}-01-01T00:00:00Z", civil(today).0);
    let v = gh(&["api", "graphql", "-f", &format!("query={q}}}"), "-f", &since])?;
    let d = &v["data"];
    let cal = &d["viewer"]["contributionsCollection"]["contributionCalendar"];
    let days: Vec<u32> = cal["weeks"].as_array()?.iter().flat_map(|w| w["contributionDays"].as_array().into_iter().flatten()).filter_map(|x| x["contributionCount"].as_u64()).map(|x| x as u32).collect();
    let n = |k: String| d[&k]["issueCount"].as_u64().unwrap_or(0) as u32;
    let year = &d["viewer"]["year"];
    Some(Git {
        at: now,
        days: days[days.len().saturating_sub(28)..].to_vec(),
        contributions_year: year["contributionCalendar"]["totalContributions"].as_u64()? as u32,
        private_year: year["restrictedContributionsCount"].as_u64().unwrap_or(0) as u32,
        open: n("open".into()),
        opened: SPANS.map(|s| n(format!("o{s}"))),
        closed: SPANS.map(|s| n(format!("c{s}"))),
    })
}

pub fn collect() {
    // This entry point runs only in the short-lived --collect process.
    // Hold the named event until process exit, including across app restarts.
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateEventW;
    unsafe {
        let Ok(_lock) = CreateEventW(None, true, false, windows::core::w!("Local\\acidrain-collect")) else { return };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
    }
    let (now, off) = (cfg::now(), utc_offset());
    let today = (now as i64 + off).div_euclid(86400);
    let mut p = Plan::load();
    let sync = crate::usage::collect(&p, now);
    let (c, old) = (Config::load(), std::mem::take(&mut p.meters));
    let mut all = vec![];
    if let Some((report, meters)) = sync {
        p.report = Some(report);
        for m in meters { merge(&mut all, m, &old, now); }
    } else if let Some(report) = &mut p.report {
        report.offline = true;
        all.clone_from(&old);
    } else {
        let mut days = spend(today, off);
        for (id, name, nation) in [("codex", "Codex", "OpenAI"), ("claude", "Claude", "Anthropic"), ("antigravity", "Antigravity", "Alphabet"), ("local", "Local models", "")] {
            let was = old.iter().find(|m| m.id == id);
            // If the usage cache cannot be read this time, yesterday's numbers are better than zeros.
            let (usd, tokens) = match &mut days {
                Some(d) => d.remove(id).unwrap_or_else(|| (vec![0.; 28], vec![0.; 28])),
                None => was.map(|m| (m.usd.clone(), m.tokens.clone())).unwrap_or_else(|| (vec![0.; 28], vec![0.; 28])),
            };
            let mut m = Meter { id: id.into(), name: name.into(), nation: nation.into(), usd, tokens, ..Default::default() };
            if id == "codex" {
                (m.windows, m.at) = codex(was, now);
            } else if let Some(x) = match id {
                "claude" => claude(),
                "antigravity" => antigravity(was, now),
                _ => None,
            } {
                (m.windows, m.at) = (x.windows, x.at);
            }
            merge(&mut all, m, &old, now);
        }
    }
    drop_ins(&c, today, now).into_iter().for_each(|m| merge(&mut all, m, &old, now));
    // Anything the user has named stays in view, even when idle.
    all.retain(|m| p.report.is_some() || c.names.contains_key(&m.id) || !m.windows.is_empty() || m.tokens.iter().chain(&m.usd).any(|v| *v > 0.));
    for m in &mut all {
        if let Some(n) = c.names.get(&m.id) {
            m.name.clone_from(n);
        } else if m.name.is_empty() {
            m.name.clone_from(&m.id);
        }
    }
    p.meters = all;
    if now - p.git.at > 1200. {
        if let Some(g) = github(now, today) {
            p.git = g;
        }
    }
    p.at = now;
    if let Ok(s) = serde_json::to_vec(&p) {
        let tmp = Plan::path().with_extension("tmp");
        if std::fs::write(&tmp, s).is_ok() {
            let _ = std::fs::rename(tmp, Plan::path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const H: f64 = 3600.;
    #[test]
    fn both_codex_windows_keep_separate_history() {
        let mut limits = CodexLimits::default();
        limits.add(r#"{"timestamp":"1970-01-01T01:00:00Z","payload":{"rate_limits":{
            "primary":{"used_percent":22,"window_minutes":300,"resets_at":18000},
            "secondary":{"used_percent":93,"window_minutes":10080,"resets_at":604800}
        }}}"#);
        let (windows, at) = limits.finish(None, H);
        assert_eq!(at,H);
        assert_eq!((windows[0].name.as_str(),windows[1].name.as_str()),("week","5 hour"));
        assert_eq!((windows[0].used,windows[1].used),(93.,22.));
        let old = Meter { windows, at, ..Default::default() };
        let mut limits = CodexLimits::default();
        limits.add(r#"{"timestamp":"1970-01-01T06:00:00Z","payload":{"rate_limits":{
            "secondary":{"used_percent":1,"window_minutes":300,"resets_at":36000},
            "primary":{"used_percent":95,"window_minutes":10080,"resets_at":604800}
        }}}"#);
        let (w,_) = limits.finish(Some(&old), 6.*H);
        assert_eq!(w[0].seen, [(H,93.), (6.*H,95.)]);
        assert_eq!(w[1].seen, [(6.*H,1.)]);
        assert_eq!(old.main(H).unwrap().name,"week");
        let mut busy = old;
        busy.windows[1].used = 99.;
        busy.windows[1].seen = vec![(H,99.)];
        assert_eq!(busy.main(H).unwrap().name,"5 hour");
    }
    #[test]
    fn zero_pace_has_no_dry_time() {
        let a = advise(99.3, Some(0.), 168.*H, Some(27.*H), 24.*H, 0);
        assert_eq!(a.head, "on target");
    }
    #[test]
    fn sleeping_command_is_bounded() {
        let start = std::time::Instant::now();
        let cmd = ["powershell.exe","-NoProfile","-Command","Start-Sleep -Seconds 30"].map(String::from);
        assert!(timed_output(&cmd, std::time::Duration::from_millis(300)).is_none());
        assert!(start.elapsed().as_secs() < 10);
    }
    #[test]
    fn burn_mode_wants_everything_used() {
        // 42% used, 14 hours to an extra reset, so 4.1%/h is needed.
        let slow = advise(42., Some(2.), 160. * H, Some(24. * H), 10. * H, 0);
        assert!(slow.warn && slow.head == "30% unused" && slow.mark == 70., "{slow:?}");
        assert!(slow.detail.starts_with("need 4.1, "));
        let fast = advise(42., Some(8.), 160. * H, Some(24. * H), 10. * H, 0);
        assert!(!fast.warn && fast.head == "dry 17:15", "{fast:?}");
    }
    #[test]
    fn normal_mode_wants_it_to_last() {
        let a = advise(42., Some(6.), 168. * H, None, 7. * H, 0);
        assert!(a.warn && a.head == "dry in 10h", "{a:?}");
        assert!(!advise(10., Some(0.1), 168. * H, None, 84. * H, 0).warn);
        // An extra reset later than the regular one changes nothing.
        assert_eq!(advise(42., Some(6.), 168. * H, Some(200. * H), 7. * H, 0), a);
    }
    #[test]
    fn a_new_subscription_is_one_json_file() {
        let today = cfg::days_from_civil(2026, 12, 26);
        let json = br#"{"id":"newai","name":"New AI","windows":[{"name":"month","used":61,"resets_at":2000000000,"hours":720}],
            "days":{"2026-12-26":{"usd":2.5,"tokens":9000},"2026-12-24":{"usd":1}}}"#;
        let now = today as f64 * 86400.;
        let (mut all, old) = (vec![], vec![]);
        merge(&mut all, drop_in(json, today, now).unwrap(), &old, now);
        assert_eq!((all[0].usd[27], all[0].usd[25], all[0].tokens[27]), (2.5, 1., 9000.));
        // A later, higher reading extends the same window's history
        let (old, mut all) = (all, vec![]);
        let mut later = drop_in(json, today, now + 60.).unwrap();
        later.windows[0].used = 64.;
        merge(&mut all, later, &old, now + 60.);
        assert_eq!(all[0].windows[0].seen, [(now, 61.), (now + 60., 64.)]);
        let p = Plan { meters: all, ..Default::default() };
        assert!(advice(&p.meters[0], p.meters[0].main(now).unwrap(), &Config::default(), now, 0).is_some());
    }
    #[test]
    fn reads_antigravity_quota() {
        let json = br#"{"command":{"data":{"groups":[
            {"name":"Gemini Models","buckets":[{"window":"weekly","remaining_fraction":0.25,"reset_time":"2026-12-27T07:54:15Z"},{"window":"5h","remaining_fraction":0.97,"reset_time":"2026-12-26T10:50:21Z"}]},
            {"name":"Claude and GPT models","buckets":[{"window":"weekly","remaining_fraction":1}]}]}}}"#;
        let m = quota(json, 5.).unwrap();
        assert_eq!(m.windows.iter().map(|w| (w.name.as_str(), w.used.round(), w.hours)).collect::<Vec<_>>(), [("Gemini week", 75., 168.), ("Gemini 5 hour", 3., 5.)]);
    }
    #[test]
    fn reads_claude_limits() {
        let json = br#"{"other":1,"cachedUsageUtilization":{"fetchedAtMs":5000,"utilization":{
            "five_hour":{"utilization":41,"utilization_precise":40.4,"resets_at":"2026-12-26T12:00:00+00:00"},
            "seven_day":{"utilization":94,"resets_at":"2026-12-28T21:00:00+00:00"},"seven_day_opus":null}}}"#;
        let m = claude_limits(json).unwrap();
        assert_eq!((m.at, m.main(0.).unwrap().used, m.windows[1].used), (5., 94., 40.4));
        assert!(claude_limits(b"{}").is_none());
    }
    #[test]
    fn pace_uses_recent_hours() {
        let p = [(1. * H, 10.), (7. * H, 20.), (9.5 * H, 44.)];
        assert_eq!(pace(&p, 0., 10. * H), Some(8.));
        assert_eq!(pace(&p[..1], 0., 2. * H), Some(5.));
        // One fresh reading late in a long window is not a burst
        assert_eq!(pace(&[(100. * H, 90.)], 0., 100. * H), Some(0.9));
        assert_eq!(pace(&[(98. * H, 90.), (99. * H, 92.)], 0., 100. * H), Some(1.));
    }
}
