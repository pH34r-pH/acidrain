//! Settings in ~/.acidrain/config.json. Edits are picked up while running.
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default())
}
pub fn dir() -> PathBuf {
    let d = home().join(".acidrain");
    let _ = std::fs::create_dir_all(&d);
    d
}
/// A pretend time for the office lights, for `--shot --at 2026-12-15T10:00:00-08:00`
pub static AT: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0., |d| d.as_secs_f64())
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Reset {
    /// A meter id, such as codex or claude
    pub provider: String,
    /// Such as 2026-12-26T16:00:00-08:00
    pub at: String,
    pub note: String,
}
/// A launcher entry. `open` is an app ID from `Get-StartApps`, a web address, or a file path.
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct App {
    pub name: String,
    pub process: String,
    pub open: String,
    pub monitor: usize,
}
/// Where the arrange hotkey puts an app: x, y, width, height as parts of the monitor's work area.
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Slot {
    pub process: String,
    pub monitor: usize,
    pub at: [f32; 4],
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(default)]
pub struct Config {
    pub primary: String,
    pub secondary: String,
    pub warning: String,
    /// primary, secondary, warning
    pub presets: Vec<[String; 3]>,
    /// Channel whose chat shows while OBS is streaming. Empty means none.
    pub twitch: String,
    /// Latitude and longitude the world is seen from. A city is close enough.
    pub home: (f32, f32),
    /// Body text and display families, from ~/.acidrain/fonts or installed in Windows
    pub text_font: String,
    pub display_font: String,
    /// Commands that print a usage meter as JSON, each a program and its arguments
    pub meters: Vec<Vec<String>>,
    /// Your own names for meters, by id
    pub names: std::collections::HashMap<String, String>,
    pub apps: Vec<App>,
    pub arrange: Vec<Slot>,
    /// How much the atmosphere moves, 0 (still) to 1. Readings always move.
    pub motion: f32,
    /// 1 shows the powers in their own colors, 0 paints them all in `primary`
    pub house_colors: f32,
    /// Extra or announced usage resets. The planner aims to use everything up before one.
    pub resets: Vec<Reset>,
    pub style_windows: bool,
}

impl Default for Config {
    fn default() -> Self {
        let p = |a: &str, b: &str, c: &str| [a.into(), b.into(), c.into()];
        Config {
            primary: "#ff2e4d".into(),
            secondary: "#19d3ff".into(),
            warning: "#ff2e4d".into(),
            presets: vec![
                p("#ff2e4d", "#19d3ff", "#ff2e4d"),
                p("#fcee0a", "#00e5d0", "#ff3b30"),
                p("#ff2bd6", "#22e0ff", "#ffc400"),
                p("#19f0a8", "#7a5cff", "#ff5a36"),
                p("#ff8a1f", "#2f8bff", "#ff2e4d"),
            ],
            twitch: String::new(),
            home: (34.05, -118.24),
            text_font: "Atkinson Hyperlegible Next".into(),
            display_font: "Space Grotesk".into(),
            meters: vec![],
            names: Default::default(),
            apps: [
                ("Discord", "Discord", "com.squirrel.Discord.Discord", 1),
                ("Battle.net", "Battle.net", "{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}\\Battle.net\\Battle.net Launcher.exe", 1),
                ("Spotify", "Spotify", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", 1),
                ("T3 Code", "T3 Code (Beta)", "com.t3tools.t3code", 2),
                ("ChatGPT", "ChatGPT", "OpenAI.Codex_2p2nqsd0c76g0!App", 2),
                ("Tailscale", "tailscale-ipn", "{6D809377-6AF0-444B-8957-A3773F02200E}\\Tailscale\\tailscale-ipn.exe", 2),
            ]
            .map(|(n, p, o, m)| App { name: n.into(), process: p.into(), open: o.into(), monitor: m })
            .into(),
            arrange: [("T3 Code (Beta)", [0., 0., 0.62, 1.]), ("ChatGPT", [0.62, 0., 0.38, 1.]), ("Discord", [0.62, 0., 0.38, 1.]), ("Spotify", [0.62, 0., 0.38, 1.]), ("Battle.net", [0.62, 0., 0.38, 1.])]
                .map(|(p, at)| Slot { process: p.into(), monitor: 1, at })
                .into(),
            motion: 1.,
            house_colors: 1.,
            resets: vec![],
            style_windows: false,
        }
    }
}

/// Replace a complete file, leaving its previous contents in place on error.
/// Check the bytes again after flushing the temporary file to catch edits made
/// while preparing this update, including edits to fields we don't understand.
pub fn replace(path: &Path, expected: Option<&[u8]>, data: &[u8]) -> io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static ID: AtomicU64 = AtomicU64::new(0);
    let tmp = path.with_extension(format!("acidrain-{}-{}.tmp", std::process::id(), ID.fetch_add(1, Ordering::Relaxed)));
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    let result = (|| {
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        if read_optional(path)?.as_deref() != expected {
            return Err(io::Error::other("file changed during update"));
        }
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}

pub fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub fn report(message: impl std::fmt::Display) {
    let _ = std::fs::write(dir().join("acidrain.log"), format!("{message}\n"));
}

impl Config {
    pub fn path() -> PathBuf {
        dir().join("config.json")
    }
    pub fn read() -> io::Result<Self> {
        let b = std::fs::read(Self::path())?;
        Ok(serde_json::from_slice(&b)?)
    }
    pub fn init() -> io::Result<Self> {
        match Self::read() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let c = Self::default();
                replace(&Self::path(), None, &serde_json::to_vec_pretty(&c)?)?;
                Ok(c)
            }
            other => other,
        }
    }
    pub fn load() -> Self {
        Self::init().unwrap_or_else(|e| {
            report(format!("Could not load config.json ({e}). Settings will remain read-only until fixed."));
            Self::default()
        })
    }
    pub fn update(&self, changes: serde_json::Value) -> io::Result<()> {
        self.update_file(&Self::path(), changes)
    }
    fn update_file(&self, path: &Path, changes: serde_json::Value) -> io::Result<()> {
        let before = std::fs::read(path)?;
        if serde_json::from_slice::<Self>(&before)? != *self {
            return Err(io::Error::other("config.json changed, reload before saving"));
        }
        let mut doc: serde_json::Value = serde_json::from_slice(&before)?;
        let object = doc.as_object_mut().ok_or_else(|| io::Error::other("expected a config object"))?;
        for (k, v) in changes.as_object().expect("internal settings patch") {
            object.insert(k.clone(), v.clone());
        }
        replace(path, Some(&before), &serde_json::to_vec_pretty(&doc)?)
    }
    pub fn color(s: &str) -> u32 {
        0xFF000000 | u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0xFFFFFF) & 0xFFFFFF
    }
    /// The next announced reset for a provider, if it is still ahead.
    pub fn announced(&self, provider: &str, now: f64) -> Option<f64> {
        self.resets.iter().filter(|r| r.provider == provider).filter_map(|r| parse_time(&r.at)).filter(|t| *t > now).min_by(f64::total_cmp)
    }
}

pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}
pub fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, doy - (153 * mp + 2) / 5 + 1)
}
/// RFC 3339, with `Z` or a numeric offset. Without either it is refused, since the zone would be a guess.
pub fn parse_time(s: &str) -> Option<f64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let base = days_from_civil(n(0, 4)?, n(5, 7)?, n(8, 10)?) * 86400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19).unwrap_or(0);
    let tail = s.get(16..)?;
    let off = if tail.ends_with('Z') {
        0
    } else {
        let i = tail.rfind(['+', '-'])?;
        let v = tail.get(i + 1..i + 3)?.parse::<i64>().ok()? * 3600 + tail.get(i + 4..i + 6)?.parse::<i64>().ok()? * 60;
        if tail.as_bytes()[i] == b'-' { -v } else { v }
    };
    Some((base - off) as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saving_preserves_invalid_stale_and_unknown_settings() {
        use serde_json::json;
        let p = std::env::temp_dir().join(format!("acidrain-test-{}-config.json", std::process::id()));
        let patch = json!({"primary":"#112233"});
        for data in [r#"{"twitch":"demo","#, r#"{"twitch":"new"}"#] {
            std::fs::write(&p, data).unwrap();
            assert!(Config::default().update_file(&p, patch.clone()).is_err());
            assert_eq!(std::fs::read_to_string(&p).unwrap(), data);
        }
        std::fs::write(&p, r#"{"future":42}"#).unwrap();
        Config::default().update_file(&p, patch).unwrap();
        let doc: serde_json::Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
        assert_eq!(doc, json!({"future":42,"primary":"#112233"}));
        assert!(replace(&p, None, b"{}").is_err());
        std::fs::remove_file(p).unwrap();
    }
    #[test]
    fn times() {
        assert_eq!(parse_time("1970-01-02T00:00:00Z"), Some(86400.));
        assert_eq!(parse_time("2026-12-26T16:00:00-08:00"), parse_time("2026-12-27T00:00:00Z"));
        assert_eq!(parse_time("2026-12-26T16:00:00"), None);
        for d in [-1, 0, 59, 11016, 20813] {
            let (y, m, dd) = civil(d);
            assert_eq!(days_from_civil(y, m, dd), d);
        }
    }
}
