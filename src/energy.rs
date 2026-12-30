//! Boot-scoped energy estimates. Watts at the components, kWh at the wall.
//! CPU, RAM, GPU0, GPU1, rest of PC (including conversion losses and standby).
use crate::{
    cfg,
    hist::{Hist, WATTS},
    sys::{self, Stats},
};
use serde::{Deserialize, Serialize};
use windows::Win32::System::{
    SystemInformation::GetTickCount64, WindowsProgramming::QueryUnbiasedInterruptTime,
};

pub const OTHER: usize = 4;
type Loads = [f64; 5];

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Model {
    pub usd_per_kwh: Option<f64>,
    pub zip: Option<String>,
    pub utility: Option<String>,
    pub psu_watts: Option<f64>,
    pub psu_rating: Option<String>,
    /// Optional lab samples (DC output watts, efficiency as a fraction).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub psu_curve: Vec<(f64, f64)>,
    pub cpu_idle_w: f64,
    pub cpu_full_w: f64,
    pub gpu_idle_w: f64,
    pub gpu_full_w: f64,
    pub ram_w: f64,
    pub platform_w: f64,
    pub psu_efficiency: f64,
    pub sleep_w: f64,
}
impl Default for Model {
    fn default() -> Self {
        Self {
            usd_per_kwh: None,
            zip: None,
            utility: None,
            psu_watts: None,
            psu_rating: None,
            psu_curve: Vec::new(),
            cpu_idle_w: 28.,
            cpu_full_w: 200.,
            gpu_idle_w: 7.,
            gpu_full_w: 150.,
            ram_w: 8.,
            platform_w: 35.,
            psu_efficiency: 0.90,
            sleep_w: 3.,
        }
    }
}

impl Model {
    pub fn estimate(&self, i: usize, util: f32) -> f64 {
        let (idle, full) = match i {
            0 => (self.cpu_idle_w, self.cpu_full_w),
            1 => (self.ram_w, self.ram_w),
            _ => (self.gpu_idle_w, self.gpu_full_w),
        };
        (idle + (full - idle) * f64::from(util.clamp(0., 100.)) / 100.).clamp(0., 5000.)
    }
    fn wall(&self, mut w: Loads) -> Loads {
        let dc = w.iter().sum::<f64>();
        w[OTHER] += dc / self.efficiency(dc) - dc;
        w
    }
    // Interpolate against DC output, never the wall input we are estimating.
    // Validate the entire curve so a bad tail cannot cause a step in the estimate.
    fn lab_efficiency(&self, dc: f64) -> Option<f64> {
        let points = &self.psu_curve;
        if points.len() < 2
            || !points
                .iter()
                .all(|&(w, e)| w.is_finite() && w > 0. && (0.1..=1.).contains(&e))
            || points.windows(2).any(|pair| pair[0].0 >= pair[1].0)
        {
            return None;
        }
        let i = points.partition_point(|&(w, _)| w < dc);
        if i == 0 {
            return Some(points[0].1);
        }
        let (lo, a) = points[i - 1];
        let Some(&(hi, b)) = points.get(i) else {
            return Some(a);
        };
        Some(a + (b - a) * ((dc - lo) / (hi - lo)))
    }

    // 80 PLUS 115 V desktop certification minima. Hold the nearest endpoint
    // outside the tested range. This is a model, not a measurement.
    pub fn efficiency(&self, dc: f64) -> f64 {
        if let Some(e) = self.lab_efficiency(dc) {
            return e;
        }
        let fixed = self.psu_efficiency.clamp(0.1, 1.);
        let Some(capacity) = self.psu_watts.filter(|v| *v > 0.) else {
            return fixed;
        };
        let pts = match self.psu_rating.as_deref() {
            Some("standard") => [80., 80., 80., 80.],
            Some("bronze") => [82., 82., 85., 82.],
            Some("silver") => [85., 85., 88., 85.],
            Some("gold") => [87., 87., 90., 87.],
            Some("platinum") => [90., 90., 92., 89.],
            Some("titanium") => [90., 92., 94., 90.],
            _ => return fixed,
        };
        let load = (dc / capacity).clamp(0.1, 1.);
        let (i, t) = if load <= 0.2 {
            (0, (load - 0.1) / 0.1)
        } else if load <= 0.5 {
            (1, (load - 0.2) / 0.3)
        } else {
            (2, (load - 0.5) / 0.5)
        };
        (pts[i] + t * (pts[i + 1] - pts[i])) / 100.
    }
}

#[derive(Default, Serialize, Deserialize, Clone)]
struct Ledger {
    boot: [u8; 16],
    uptime: u64,
    awake: u64,
    backfill_ms: u64,
    kwh: Loads,
}
impl Ledger {
    fn valid(&self, id: [u8; 16], now: u64, awake: u64) -> bool {
        self.boot == id
            && self.uptime <= now
            && self.awake <= awake
            && self.backfill_ms <= self.uptime
            && self.kwh.iter().all(|v| v.is_finite() && *v >= 0.)
    }
    fn charge(&mut self, now: u64, awake: u64, watts: Loads, sleep_w: f64, backfill: bool) {
        let dt = now.saturating_sub(self.uptime);
        let active = awake.saturating_sub(self.awake).min(dt);
        for (k, w) in self.kwh.iter_mut().zip(watts) {
            *k += w * active as f64 / 3.6e9
        }
        self.kwh[OTHER] += sleep_w.clamp(0., 500.) * (dt - active) as f64 / 3.6e9;
        if backfill {
            self.backfill_ms += dt
        }
        self.uptime = now;
        self.awake = awake;
    }
}

#[derive(Default)]
pub struct Meter {
    pub tariff: crate::rates::Tariff,
    ledger: Ledger,
    pub watts: Loads,
    pub modeled: [bool; 4],
    started: bool,
    persistent: bool,
    saved: u64,
}
impl Meter {
    pub fn total(&self) -> f64 {
        self.ledger.kwh.iter().sum()
    }
    pub fn kwh(&self, i: usize) -> f64 {
        self.ledger.kwh[i]
    }
    pub fn backfill_hours(&self) -> f64 {
        self.ledger.backfill_ms as f64 / 3.6e6
    }
    fn restore(&mut self, now: u64, awake: u64, persist: bool) {
        let Some(id) = sys::boot_id() else { return };
        self.persistent = persist;
        self.ledger = std::fs::read(cfg::dir().join("energy.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Ledger>(&b).ok())
            .filter(|l| l.valid(id, now, awake))
            .unwrap_or(Ledger {
                boot: id,
                ..Default::default()
            });
    }
    pub fn save(&mut self) {
        if !self.persistent {
            return;
        }
        let file = cfg::dir().join("energy.json");
        let write = || -> std::io::Result<()> {
            let prev = cfg::read_optional(&file)?;
            cfg::replace(&file, prev.as_deref(), &serde_json::to_vec(&self.ledger)?)
        };
        if let Err(e) = write() {
            cfg::report(format!("Energy checkpoint: {e}"))
        }
        self.saved = self.ledger.uptime;
    }
}

// Start with the mean over available history within the missing part of this boot.
// When there is no history, use idle draws instead of extrapolating a transient peak.
fn historical(h: &Hist, ms: u64, model: &Model, gpus: usize, other: f64) -> Loads {
    let since = ((cfg::now() - ms as f64 / 1000.) / 60.) as u32;
    let mut sum = [0.; 5];
    let mut n = 0;
    for (_, v) in h.rows.iter().filter(|(m, _)| *m >= since) {
        for i in 0..(2 + gpus.min(2)) {
            sum[i] += if v[WATTS + i] >= 0. {
                v[WATTS + i] as f64
            } else {
                model.estimate(i, v[i])
            };
        }
        n += 1;
    }
    for (i, value) in sum.iter_mut().take(2 + gpus.min(2)).enumerate() {
        *value = if n == 0 {
            model.estimate(i, 0.)
        } else {
            *value / n as f64
        }
    }
    sum[OTHER] = other;
    model.wall(sum)
}

pub fn sample(s: &mut Stats, h: &Hist, m: &Model, persist: bool) {
    let now = unsafe { GetTickCount64() };
    let mut ticks = 0;
    if !unsafe { QueryUnbiasedInterruptTime(&mut ticks) }.as_bool() {
        return;
    }
    let awake = ticks / 10000;
    let e = &mut s.energy;
    e.tariff.refresh(m);
    if !e.started {
        e.restore(now, awake, persist)
    }
    let mut w = [0.; 5];
    e.modeled = [s.cpu_watts.is_none(), true, false, false];
    w[0] = s
        .cpu_watts
        .map(f64::from)
        .unwrap_or_else(|| m.estimate(0, s.cpu));
    w[1] = m.estimate(1, 0.);
    w[OTHER] = m.platform_w.clamp(0., 5000.);
    for (j, g) in s.gpus.iter().enumerate() {
        let i = (j + 2).min(OTHER);
        w[i] += g
            .watts
            .map(f64::from)
            .unwrap_or_else(|| m.estimate(i, g.util as f32));
        if i < OTHER {
            e.modeled[i] = g.watts.is_none()
        }
    }
    let current = m.wall(w);
    let dt = now.saturating_sub(e.ledger.uptime);
    let gap = !e.started || dt > 30000;
    let mean = if gap {
        historical(h, dt, m, s.gpus.len(), w[OTHER])
    } else {
        std::array::from_fn(|i| (e.watts[i] + current[i]) / 2.)
    };
    e.ledger.charge(now, awake, mean, m.sleep_w, gap);
    e.watts = current;
    e.started = true;
    if e.saved == 0 || now.saturating_sub(e.saved) >= 60000 {
        e.save()
    }
}

pub fn demo() -> Meter {
    let mut e = Meter {
        watts: [68., 8., 28., 170., 70.],
        modeled: [false, true, false, false],
        ..Default::default()
    };
    e.tariff.price = Some(0.105812);
    e.tariff.label = "Demo residential".into();
    e.ledger.charge(
        52 * 3600000,
        52 * 3600000,
        [51., 8., 33., 72., 62.],
        3.,
        false,
    );
    e
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_identifies_the_current_boot() {
        let id = sys::boot_id().expect("Windows boot GUID");
        assert_ne!(id, [0; 16]);
        assert_eq!(sys::boot_id(), Some(id));
    }
    #[test]
    fn counts_sleep_once_and_survives_restart() {
        let mut l = Ledger::default();
        l.charge(3600000, 3600000, [100., 0., 0., 0., 0.], 3., true);
        let mut copy: Ledger = serde_json::from_slice(&serde_json::to_vec(&l).unwrap()).unwrap();
        assert!(copy.valid([0; 16], 7200000, 3600000));
        assert!(!copy.valid([1; 16], 7200000, 3600000));
        assert!(!copy.valid([0; 16], 10, 10));
        copy.charge(7200000, 3600000, [500.; 5], 3., false);
        assert_eq!(copy.kwh, [0.1, 0., 0., 0., 0.003]);
        assert_eq!(copy.backfill_ms, 3600000);
    }
    #[test]
    fn efficiency_curve() {
        let m = Model {
            psu_watts: Some(1000.),
            psu_rating: Some("gold".into()),
            ..Default::default()
        };
        assert_eq!(m.efficiency(200.), 0.87);
        assert_eq!(m.efficiency(500.), 0.90);
        assert!((m.efficiency(350.) - 0.885).abs() < 1e-8);
    }
    #[test]
    fn measured_curve_overrides_rating_and_clamps_to_endpoints() {
        let m:Model = serde_json::from_str(r#"{"psu_rating":"gold","psu_watts":1050,
            "psu_curve":[[53.16,0.8305],[106.28,0.8872],[212.37,0.9169],[530.67,0.9253],[1059.8,0.9005]]}"#).unwrap();
        assert_eq!(m.efficiency(10.), 0.8305);
        assert_eq!(m.efficiency(1100.), 0.9005);
        assert!((m.efficiency(371.52) - 0.9211).abs() < 1e-9);
        for (output, input) in [
            (53.16, 64.01),
            (106.28, 119.79),
            (212.37, 231.62),
            (530.67, 573.53),
            (1059.8, 1176.91),
        ] {
            let wall = m.wall([output, 0., 0., 0., 0.]);
            assert!((wall.iter().sum::<f64>() - input).abs() < 0.08);
        }
    }
    #[test]
    fn malformed_curve_uses_existing_fallbacks() {
        let mut m = Model::default();
        for bad in [(100., 0.89), (95., 0.85), (200., 0.), (200., 92.)] {
            m.psu_curve = vec![(100., 0.85), bad];
            assert_eq!(m.efficiency(75.), 0.90);
        }
        m.psu_watts = Some(1000.);
        m.psu_rating = Some("gold".into());
        assert_eq!(m.efficiency(200.), 0.87);
    }
    #[test]
    fn conversion_losses_and_price() {
        let m = Model::default();
        let w = m.wall([90., 0., 0., 0., 0.]);
        assert!((w[4] - 10.).abs() < 1e-6);
        assert!((w.iter().sum::<f64>() * 24. / 1000. * 0.105812 - 0.2539488).abs() < 1e-8);
    }
    #[test]
    fn prefers_sensor_watts_and_counts_only_present_cards() {
        let mut h = Hist::default();
        let mut v = [0.; crate::hist::N];
        v[WATTS..WATTS + 4].copy_from_slice(&[50., 8., 101., 125.]);
        h.rows.push_back(((cfg::now() / 60.) as u32, v));
        let x = historical(&h, 60000, &Model::default(), 1, 35.);
        assert_eq!(&x[..4], &[50., 8., 101., 0.]);
    }
}
