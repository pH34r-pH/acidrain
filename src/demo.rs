//! Invented numbers for screenshots and for trying the scene without any accounts.
use crate::cfg::{self, Config};
use crate::hist::{self, Hist};
use crate::plan::{Git, Meter, Plan, Window};
use crate::sys::{Disk, Gpu, Stats};

#[allow(clippy::field_reassign_with_default)]
pub fn world() -> (Config, Plan, Hist, Stats) {
    let now = cfg::now();
    let wobble = |i: usize, k: f32| ((i as f32 * k).sin() + (i as f32 * k * 2.7 + 1.).sin() * 0.5) / 1.5;
    let c = Config { twitch: "your_channel".into(), ..Default::default() };
    let p = Plan {
        at: now,
        report: Some(crate::usage::Report {
            tokens_at: now, groups: [
                ("Effective usage stretch / last 7d", ["Codex / 1.5x / ~4M saved", "Claude / 1.6x / ~2M saved", "Today / 2x / ~1M saved"]),
                ("Where it saves / all time", ["Reads / 2.2x / ~5M saved", "Search + compose / 4x / ~1M saved", "Shell / 1.1x / ~1M saved"]),
            ].into_iter().map(|(label, entries)| crate::usage::Group {
                title: "LeanCTX / savings".into(), account: label.into(), at: now,
                entries: entries.into_iter().zip([65., 61., 50.]).map(|(s,n)| (s.into(),n)).collect(),
                ..Default::default()
            }).collect(),
            ..Default::default()
        }),
        meters: vec![
            Meter {
                id: "codex".into(),
                name: "Codex".into(),
                nation: "OpenAI".into(),
                at: now,
                windows: vec![Window { name: "week".into(), used: 34., resets_at: now + 128. * 3600., hours: 168., seen: vec![(now - 40. * 3600., 0.), (now - 3. * 3600., 31.), (now - 600., 34.)] }],
                usd: (0..28).map(|i| 14. + 9. * wobble(i, 0.8) as f64).collect(),
                tokens: (0..28).map(|i| 9e7 + 6e7 * wobble(i, 0.8) as f64).collect(),
            },
            Meter {
                id: "claude".into(),
                name: "Claude".into(),
                nation: "Anthropic".into(),
                at: now - 300.,
                windows: vec![
                    Window { name: "5 hour".into(), used: 22., resets_at: now + 7200., hours: 5., seen: vec![(now - 7200., 14.), (now - 300., 22.)] },
                    Window { name: "week".into(), used: 48., resets_at: now + 260000., hours: 168., seen: vec![(now - 90000., 46.), (now - 300., 48.)] },
                ],
                usd: (0..28).map(|i| 9. + 5. * wobble(i, 1.1) as f64).collect(),
                tokens: (0..28).map(|i| 6e7 + 4e7 * wobble(i, 1.1) as f64).collect(),
            },
            Meter {
                id: "antigravity".into(),
                name: "Antigravity".into(),
                nation: "Alphabet".into(),
                at: now,
                windows: vec![Window { name: "Gemini week".into(), used: 12., resets_at: now + 400000., hours: 168., seen: vec![(now - 150000., 6.), (now - 9000., 12.)] }],
                usd: (0..28).map(|i| (3. + 4. * wobble(i, 1.7) as f64).max(0.)).collect(),
                tokens: (0..28).map(|i| (2e7 + 3e7 * wobble(i, 1.7) as f64).max(0.)).collect(),
            },
            Meter {
                id: "opencode".into(), name: "OpenCode".into(), at: now,
                windows: [(5., 25.), (168., 43.), (720., 38.)].into_iter().map(|(hours,used)| Window {
                    name: format!("{hours}h"), hours, used, resets_at: now + hours * 1800., seen: vec![],
                }).collect(),
                tokens: (0..28).map(|i| 1e7 + wobble(i, 3.) as f64 * 1e7).collect(),
                ..Default::default()
            },
            Meter { id: "local".into(), name: "Local models".into(), tokens: (0..28).map(|i| (3e5 + 4e5 * wobble(i, 2.1) as f64).max(0.)).collect(), ..Default::default() },
        ],
        git: Git {
            at: now,
            days: (0..28).map(|i| (12. + 11. * wobble(i, 1.3)).max(0.) as u32).collect(),
            contributions_year: 1630,
            private_year: 710,
            open: 42,
            opened: [6, 11, 19, 37],
            closed: [4, 14, 25, 40],
        },
    };
    let mut h = Hist::default();
    let minute = (now / 60.) as u32;
    for i in 0..1441usize {
        let day = 0.5 + 0.5 * (i as f32 / 1440. * std::f32::consts::TAU - 2.2).sin();
        let n = |k: f32| 0.5 + 0.5 * wobble(i, k);
        let game = if (900..1120).contains(&i) { 1. } else { 0. };
        h.add(
            minute - 1440 + i as u32,
            [
                6. + 26. * day * n(0.09) + 30. * game,
                48. + 14. * day + 6. * n(0.02),
                2. + 4. * n(0.05) + 86. * game,
                if i > 1200 { 60. + 20. * n(0.03) } else { 1. },
                4e4 + 3e6 * day * n(0.11).powi(3),
                2e5 + 6e7 * n(0.07).powi(6),
                2e4 + 2e5 * n(0.13),
                44. + 16. * day + 12. * game,
                34. + 36. * game,
                32. + if i > 1200 { 30. } else { 0. },
                34. + day * 51. * n(0.06) + game * 47., 8.,
                10. + 21. * n(0.05) + game * 132.,
                if i > 1200 { 130. + 42. * n(0.05) } else { 9. },
                2. + 14. * n(0.08), 44. + 6. * day,
            ],
        );
    }
    let gpu = |util, temp, watts, used| Gpu { name: "RTX 0000".into(), util, unavailable: false, temp, watts: Some(watts as f32), fan: Some(32), used, total: 12., ..Default::default() };
    let mut s = Stats::default();
    s.services.rows = crate::services::demo();
    s.cpu = 23.;
    s.cpu_temp = 56.;
    s.cooler = Some(crate::hardware::Cooler { liquid: 32.4, rpm: 1320 });
    s.energy = crate::energy::demo();
    s.mem_total = 31.8;
    s.mem_free = 12.4;
    s.gpus = vec![gpu(4, 41, 28, 1.6), gpu(74, 63, 170, 9.2)];
    s.radeon = Some(crate::radeon::Sample { util: Some(8), temp: Some(46.), shared_bytes: Some(64 << 20) });
    s.rx = 1.9e6;
    s.tx = 2.1e5;
    s.disk_read = 2.2e7;
    s.disk_write = 6.1e6;
    s.disks = vec![Disk { name: "C:".into(), free: 410., pct: 0.56 }];
    s.time = "21:47".into();
    s.date = "Fri 13 Nov".into();
    s.uptime = "up 2d 4h".into();
    s.running = ["Discord", "T3 Code (Beta)", "tailscale-ipn"].map(String::from).into();
    debug_assert_eq!(h.series(hist::CPU).len(), 96);
    (c, p, h, s)
}
