//! All geographic matching happens on this machine. The worker retains only a ZIP.
use crate::{cfg, energy::Model};
use std::{collections::HashMap, sync::OnceLock, time::Duration};

static LOCAL: OnceLock<Option<String>> = OnceLock::new();
type Database = (HashMap<String, (String, f64)>, HashMap<String, Vec<String>>);
static DB: OnceLock<Option<Database>> = OnceLock::new();

fn file(name: &str) -> Option<Vec<u8>> {
    std::fs::read(cfg::dir().join("rates").join(name)).ok()
}

pub fn start(m: &Model) {
    if m.zip.is_some() || m.usd_per_kwh.is_some() {
        return;
    }
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("local-rate".into())
            .spawn(|| {
                let _ = LOCAL.set(locate());
            });
    });
}

fn locate() -> Option<String> {
    // Suppress the Windows permission prompt. No IP geolocation or web geocoder.
    let script = r#"
        Add-Type -AssemblyName System.Device
        $w=[System.Device.Location.GeoCoordinateWatcher]::new()
        try {
            if ($w.TryStart($true,[TimeSpan]::FromSeconds(7))) {
                for($i=0; $i -lt 25 -and $w.Position.Location.IsUnknown; $i++) { Start-Sleep -Milliseconds 100 }
                $p=$w.Position.Location
                if (!$p.IsUnknown -and $p.HorizontalAccuracy -le 5000) {
                    [String]::Format([Globalization.CultureInfo]::InvariantCulture,'{0} {1}',$p.Longitude,$p.Latitude)
                }
            }
        } finally { $w.Dispose() }
    "#;
    let exe = std::path::PathBuf::from(std::env::var_os("SystemRoot")?)
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let result = crate::plan::timed_output(
        &[
            exe.to_str()?,
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            script,
        ]
        .map(String::from),
        Duration::from_secs(11),
    )?;
    let mut xy = std::str::from_utf8(&result).ok()?.split_whitespace();
    zone(
        &file("zcta.bin")?,
        xy.next()?.parse().ok()?,
        xy.next()?.parse().ok()?,
    )
}

fn word(data: &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(..4)?.try_into().ok()?))
}
fn zone(mut data: &[u8], x: f64, y: f64) -> Option<String> {
    while !data.is_empty() {
        let head = data.get(..24)?;
        let size = word(&head[20..])? as usize;
        let mut rings = data.get(24..24 + size)?;
        data = data.get(24 + size..)?;
        let fc = |n: usize| f32::from_le_bytes(head[n..n + 4].try_into().unwrap()) as f64;
        let (l, b, r, t) = (fc(4), fc(8), fc(12), fc(16));
        if !(l..=r).contains(&x) || !(b..=t).contains(&y) {
            continue;
        }
        let (px, py) = ((x - l) * 65535. / (r - l), (y - b) * 65535. / (t - b));
        let mut inside = false;
        while !rings.is_empty() {
            let n = word(rings)? as usize;
            let mut last = None;
            for p in rings.get(4..4 + 4 * n)?.as_chunks::<4>().0 {
                let u = u16::from_le_bytes([p[0], p[1]]) as f64;
                let v = u16::from_le_bytes([p[2], p[3]]) as f64;
                if let Some((a, b)) = last {
                    if (v > py) != (b > py) && px < u + (a - u) * (py - v) / (b - v) {
                        inside = !inside
                    }
                }
                last = Some((u, v));
            }
            rings = &rings[4 + 4 * n..];
        }
        if inside {
            return Some(format!("{:05}", word(head)?));
        }
    }
    None
}

#[derive(Default)]
pub struct Tariff {
    pub price: Option<f64>,
    pub label: String,
    pub zip: Option<String>,
    pub next: Option<String>,
    key: Option<(String, Option<String>, Option<f64>)>,
}

impl Tariff {
    pub fn refresh(&mut self, m: &Model) {
        start(m);
        let local = LOCAL.get();
        let zip = m
            .zip
            .clone()
            .or_else(|| local.cloned().flatten())
            .unwrap_or_default();
        let key = (zip.clone(), m.utility.clone(), m.usd_per_kwh);
        if self.key.as_ref() == Some(&key) {
            return;
        }
        if m.usd_per_kwh.is_none() && m.zip.is_none() && local.is_none() {
            self.label = "Checking local rate...".into();
            self.price = None;
            self.next = None;
            self.key = None;
            return;
        }
        *self = if let Some(rate) = m.usd_per_kwh {
            Self {
                price: Some(rate.clamp(0., 100.)),
                label: "Custom".into(),
                ..Self::default()
            }
        } else if zip.is_empty() {
            Self {
                label: "Set power.zip or usd_per_kwh".into(),
                ..Self::default()
            }
        } else {
            let db = DB.get_or_init(|| serde_json::from_slice(&file("utilities.json")?).ok());
            Self::resolve(db.as_ref(), &zip, m.utility.as_deref())
        };
        self.key = Some(key);
    }
    pub fn display(&self, details: bool, streaming: bool) -> String {
        if streaming {
            return self.price.map_or_else(
                || "Rate unavailable".into(),
                |r| format!("Residential  /  {:.4} cents/kWh", r * 100.),
            );
        }
        if details {
            if let Some(zip) = &self.zip {
                return format!("{zip}  /  {}", self.label);
            }
        } else if let Some(price) = self.price {
            return format!("{}  /  {:.4} cents/kWh", self.label, price * 100.);
        }
        self.label.clone()
    }
    fn resolve(db: Option<&Database>, zip: &str, id: Option<&str>) -> Self {
        let Some((providers, ids)) = db
            .and_then(|(p, z)| Some((p, z.get(zip)?)))
            .filter(|(_, ids)| !ids.is_empty())
        else {
            return Self {
                label: "No ZIP match / set usd_per_kwh".into(),
                ..Self::default()
            };
        };
        let pos = ids
            .iter()
            .position(|s| Some(s.as_str()) == id)
            .or_else(|| (ids.len() == 1).then_some(0));
        let Some(i) = pos else {
            return Self {
                zip: Some(zip.into()),
                label: format!("Click to choose utility ({} options)", ids.len()),
                next: Some(ids[0].clone()),
                ..Self::default()
            };
        };
        let Some((name, avg)) = providers.get(&ids[i]) else {
            return Self::default();
        };
        let (price, title) = if ids[i] == "17470-WA" {
            (0.105812, "Snohomish PUD".to_string())
        } else {
            (
                *avg,
                format!("{} / 2025 avg", name.split(" - (").next().unwrap_or(name)),
            )
        };
        let multiple = ids.len() > 1;
        Self {
            price: Some(price),
            zip: Some(zip.into()),
            label: format!("{title}{}", if multiple { "  >" } else { "" }),
            next: multiple.then(|| ids[(i + 1) % ids.len()].clone()),
            key: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn provider_selection() {
        let db: Database =
            serde_json::from_slice(&std::fs::read("rates/utilities.json").unwrap()).unwrap();
        let choose = |zip: &str, id: Option<&str>| Tariff::resolve(Some(&db), zip, id);
        assert_eq!(choose("98290", None).price, Some(0.105812));
        let local = choose("98290", None);
        assert!(local.display(true, false).contains("98290"));
        assert!(!local.display(false, false).contains("98290"));
        assert!(!local.display(true, true).contains("Snohomish"));
        assert!(!local.display(true, true).contains("98290"));
        assert_eq!(choose("98296", None).price, None);
        assert_eq!(choose("98296", Some("17470-WA")).price, Some(0.105812));
        assert!(choose("02139", None).price.is_some());
        assert!(choose("00000", None).price.is_none());
        assert_ne!(choose("10001", None).price, Some(0.105812));
    }
    #[test]
    fn local_polygons() {
        let data = std::fs::read("rates/zcta.bin").unwrap();
        assert_eq!(zone(&data, -122.091, 47.913).as_deref(), Some("98290"));
        assert_eq!(zone(&data, -73.996, 40.750).as_deref(), Some("10001"));
        assert_eq!(zone(&data, 0., 0.), None);
        assert_eq!(zone(&data[..128], 0., 0.), None);
    }
}
