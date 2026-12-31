//! One averaged row a minute, kept for 24 hours, and what is normal within it.
use crate::cfg;
use std::collections::VecDeque;
use std::io::Write;

pub const WATTS: usize = 10; // CPU, RAM, GPU0, GPU1
// Integrated graphics share package power. Append their independent readings
// after the v2 fields so the time series for existing cards keep their IDs.
pub const IGPU: usize = WATTS + 4;
pub const IGPU_TEMP: usize = IGPU + 1;
pub const N: usize = IGPU_TEMP + 1;
pub const CPU: usize = 0;
pub const MEM: usize = 1;
pub const GPU: usize = 2; // and 3
pub const NET: usize = 4;
pub const DISK: usize = 5;
pub const FAULT: usize = 6;
// 7 is the CPU's temperature, 8 and 9 the GPUs'
const DAY: usize = 1440;
/// min, median, max to use until enough history exists
const GUESS: [[f32; 3]; N] = [
    [0., 15., 100.], [30., 70., 100.], [0., 5., 100.], [0., 5., 100.], [0., 2e4, 5e7], [0., 5e5, 5e8], [0., 3e4, 2e6],
    [35., 50., 90.], [28., 45., 84.], [28., 45., 84.],
    [0., 50., 200.], [0., 8., 16.], [0., 20., 150.], [0., 20., 150.],
    [0., 5., 100.], [28., 45., 84.],
];

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct St {
    pub min: f32,
    pub max: f32,
    pub mean: f32,
    pub median: f32,
    pub mode: f32,
}

#[derive(Default)]
pub struct Hist {
    pub rows: VecDeque<(u32, [f32; N])>,
    pub st: [St; N],
    acc: [f32; N],
    n: [u32; N],
    minute: u32,
    persist: bool,
}

/// IO spans orders of magnitude, so it is compared on a log scale.
pub fn scale(i: usize, v: f32) -> f32 {
    if (NET..=FAULT).contains(&i) { (1. + v.max(0.) / 1000.).ln() } else { v }
}

pub fn stats(v: &mut [f32]) -> St {
    if v.is_empty() {
        return St::default();
    }
    v.sort_by(f32::total_cmp);
    let (min, max) = (v[0], v[v.len() - 1]);
    // Mode of a continuous reading: the middle of the fullest of 40 equal bins.
    let mut bins = [0u32; 40];
    let w = (max - min) / 40.;
    for x in v.iter() {
        bins[if w > 0. { (((x - min) / w) as usize).min(39) } else { 0 }] += 1;
    }
    let top = (0..40).max_by_key(|i| (bins[*i], 40 - i)).unwrap_or(0);
    let mid = v.len() / 2;
    St {
        min,
        max,
        mean: v.iter().sum::<f32>() / v.len() as f32,
        median: if v.len() % 2 == 1 { v[mid] } else { (v[mid - 1] + v[mid]) / 2. },
        mode: min + (top as f32 + if w > 0. { 0.5 } else { 0. }) * w,
    }
}

impl Hist {
    fn path() -> std::path::PathBuf {
        cfg::dir().join("history-v3.bin")
    }
    pub fn load() -> Hist {
        let mut h = Hist { persist: true, ..Default::default() };
        h.minute = (cfg::now() / 60.) as u32;
        let oldest = h.minute.saturating_sub(DAY as u32);
        let raw = match std::fs::read(Self::path()) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let b = match std::fs::read(cfg::dir().join("history-v2.bin")) {
                    Ok(old) => migrate_v2(&old),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        migrate(&std::fs::read(cfg::dir().join("history.bin")).unwrap_or_default())
                    }
                    Err(_) => return h,
                };
                if !b.is_empty() { let _ = cfg::replace(&Self::path(), None, &b); }
                b
            }
            Err(_) => return h,
        };
        for r in raw.as_chunks::<{4 + 4 * N}>().0 {
            let f = |i: usize| [r[i], r[i + 1], r[i + 2], r[i + 3]];
            let m = u32::from_le_bytes(f(0));
            let v = std::array::from_fn(|i| f32::from_le_bytes(f(4 + i * 4)));
            if (oldest..=h.minute).contains(&m) && v.iter().all(|x: &f32| x.is_finite()) {
                h.rows.push_back((m, v));
            }
        }
        let keep: Vec<u8> = h.rows.iter().flat_map(bytes).collect();
        if keep.len() != raw.len() {
            let _ = std::fs::write(Self::path(), keep);
        }
        h.recount();
        h
    }
    /// Adds a reading. Returns true when a minute was completed.
    pub fn add(&mut self, minute: u32, v: [f32; N]) -> bool {
        let mut done = false;
        if self.minute != minute && self.n[CPU] > 0 {
            let row = (self.minute, std::array::from_fn(|i| if self.n[i] == 0 { -1. } else { self.acc[i] / self.n[i] as f32 }));
            self.rows.push_back(row);
            while self.rows.front().is_some_and(|r| r.0 + (DAY as u32) < minute) {
                self.rows.pop_front();
            }
            if self.persist {
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(Self::path()) {
                    let _ = f.write_all(&bytes(&row));
                }
            }
            self.recount();
            self.acc = [0.; N];
            self.n = [0; N];
            done = true;
        }
        self.minute = minute;
        for (i, x) in v.into_iter().enumerate() {
            if x >= 0. && x.is_finite() { self.n[i] += 1; self.acc[i] += x; }
        }
        done
    }
    fn recount(&mut self) {
        for i in 0..N {
            let mut v: Vec<f32> = self.rows.iter().map(|r| r.1[i]).filter(|v| *v >= 0.).collect();
            self.st[i] = stats(&mut v);
        }
    }
    /// Where `v` sits in the last day: 0 at the minimum, 0.5 at the median, 1 at the maximum.
    pub fn level(&self, i: usize, v: f32) -> f32 {
        let (s, g) = (self.st[i], GUESS[i]);
        // Blend from the built-in range to the measured one over the first hour.
        let k = (self.rows.len() as f32 / 60.).min(1.);
        let at = |m: f32, d: f32| scale(i, d) * (1. - k) + scale(i, m) * k;
        let (lo, mid, hi, x) = (at(s.min, g[0]), at(s.median, g[1]), at(s.max, g[2]), scale(i, v));
        let part = |a: f32, b: f32| if b - a > 1e-3 { ((x - a) / (b - a)).clamp(0., 1.) } else { 0. };
        if x <= mid { 0.5 * part(lo, mid) } else { 0.5 + 0.5 * part(mid, hi) }
    }
    /// 96 quarter-hour averages ending now. Gaps stay empty.
    pub fn series(&self, i: usize) -> [Option<f32>; 96] {
        let mut sum = [(0f32, 0u32); 96];
        for (m, v) in &self.rows {
            let ago = (self.minute.saturating_sub(*m) / 15) as usize;
            if ago < 96 && v[i] >= 0. {
                sum[95 - ago].0 += v[i];
                sum[95 - ago].1 += 1;
            }
        }
        sum.map(|(s, n)| if n > 0 { Some(s / n as f32) } else { None })
    }
}
fn migrate_v2(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for row in raw.as_chunks::<{4 + 4 * IGPU}>().0 {
        out.extend_from_slice(row);
        for _ in IGPU..N { out.extend_from_slice(&(-1f32).to_le_bytes()); }
    }
    out
}

// Preserve utilization but discard the old Radeon-as-CPU proxy. -1 is a gap.
fn migrate(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for r in raw.as_chunks::<44>().0 {
        out.extend_from_slice(&r[..32]);
        out.extend_from_slice(&(-1f32).to_le_bytes());
        out.extend_from_slice(&r[36..]);
        for _ in WATTS..N { out.extend_from_slice(&(-1f32).to_le_bytes()); }
    }
    out
}

fn bytes(r: &(u32, [f32; N])) -> Vec<u8> {
    r.0.to_le_bytes().into_iter().chain(r.1.iter().flat_map(|v| v.to_le_bytes())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migration_drops_proxy_and_keeps_gaps() {
        let old = bytes(&(23, [44.; N]));
        let new = migrate(&old[..44]);
        let mut v = [44.; N];
        v[7] = -1.;
        v[WATTS..].fill(-1.);
        assert_eq!(new, bytes(&(23, v)));
        let mut h = Hist::default();
        h.add(23, v);
        h.add(24, v);
        assert!(h.series(WATTS).iter().all(Option::is_none));
    }
    #[test]
    fn migration_keeps_each_v2_row_and_leaves_integrated_history_empty() {
        let mut old = Vec::new();
        let mut expected = Vec::new();
        for m in [12, 13] {
            let mut v = std::array::from_fn(|i| i as f32 + m as f32);
            old.extend_from_slice(&bytes(&(m, v))[..4 + 4 * IGPU]);
            v[IGPU..].fill(-1.);
            expected.extend(bytes(&(m, v)));
        }
        old.push(0);
        assert_eq!(migrate_v2(&old), expected);
    }
    #[test]
    fn known_stats() {
        let s = stats(&mut [10., 10., 10., 20., 50.]);
        assert_eq!((s.min, s.max, s.mean, s.median), (10., 50., 20., 10.));
        assert!((s.mode - 10.5).abs() < 1e-3);
        assert_eq!(stats(&mut [7., 7.]).mode, 7.);
    }
    #[test]
    fn level_follows_the_day() {
        let mut h = Hist::default();
        for m in 0..=100u32 {
            h.add(1000 + m, [m as f32; N]);
        }
        assert_eq!(h.rows.len(), 100);
        assert_eq!((h.level(CPU, 0.), h.level(CPU, 49.5), h.level(CPU, 500.)), (0., 0.5, 1.));
        assert!(h.series(CPU)[95].is_some() && h.series(CPU)[0].is_none());
    }
}
