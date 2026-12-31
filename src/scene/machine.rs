use super::*;
const POWER: u32 = 0xFFFFC46F;
fn shared_memory(bytes: u64) -> String {
    match bytes {
        0..=1_048_575 => format!("{} KiB shared", bytes / 1024),
        1_048_576..=1_073_741_823 => format!("{} MiB shared", bytes >> 20),
        _ => format!("{:.1} GiB shared", bytes as f64 / 1_073_741_824.),
    }
}

pub(super) fn draw(at: [f32; 4], w: &World, c: &mut Rec) {
    let [x0, y0, pw, _] = at;
    let (x, r) = (x0 + 34., x0 + pw - 34.);
    let (s, warn) = (Config::color(&w.c.secondary), Config::color(&w.c.warning));
    let have = w.h.rows.len();
    let empty = crate::sys::Gpu::default();
    let g = |i: usize| w.s.gpus.get(i).unwrap_or(&empty);
    let (g0, g1) = (g(0), g(1));
    let mem = 100. * (1. - w.s.mem_free / w.s.mem_total.max(1.));
    let deg = |t: f32| {
        if t > 0. {
            format!("{t:.0}\u{b0}C")
        } else {
            "--\u{b0}C".into()
        }
    };
    let pct = |v: f32| format!("{v:.0}%");
    let integrated = w.s.radeon.unwrap_or_default();
    let rows = [
        (
            "CPU",
            hist::CPU,
            w.s.cpu,
            pct(w.s.cpu),
            deg(w.s.cpu_temp),
            w.s.cpu_temp > 85.,
        ),
        (
            "RAM",
            hist::MEM,
            mem,
            pct(mem),
            gb(w.s.mem_free),
            low_memory(w.s),
        ),
        (
            "GPU0",
            hist::GPU,
            g0.util as f32,
            pct(g0.util as f32),
            deg(g0.temp as f32),
            g0.temp > 82,
        ),
        (
            "GPU1",
            hist::GPU + 1,
            g1.util as f32,
            pct(g1.util as f32),
            deg(g1.temp as f32),
            g1.temp > 82,
        ),
        (
            ["GPU0", "GPU1", "GPU2"][w.s.gpus.len().min(2)],
            hist::IGPU,
            integrated.util.map_or(-1., |v| v as f32),
            integrated
                .util
                .map_or_else(|| "--".into(), |v| pct(v as f32)),
            deg(integrated.temp.unwrap_or_default()),
            integrated.temp.is_some_and(|t| t > 82.),
        ),
        (
            "NET",
            hist::NET,
            w.s.rx + w.s.tx,
            rate(w.s.rx + w.s.tx),
            String::new(),
            false,
        ),
        (
            "DISK",
            hist::DISK,
            w.s.disk_read + w.s.disk_write,
            rate(w.s.disk_read + w.s.disk_write),
            String::new(),
            false,
        ),
    ];
    let full = pw - 68.;
    let visible = |i: usize| {
        if i == hist::IGPU {
            return w.s.radeon.is_some();
        }
        !(hist::GPU..=hist::GPU + 1).contains(&i)
            || w.s
                .gpus
                .get(i - hist::GPU)
                .is_some_and(|gpu| !gpu.unavailable)
    };
    let e = &w.s.energy;
    let peak = (0..4)
        .map(|i| w.h.st[hist::WATTS + i].max.max(e.watts[i] as f32))
        .fold(200f32, f32::max);
    let scale = (peak / 50.).ceil() * 50.;
    let pitch = 457. / rows.iter().filter(|row| visible(row.1)).count() as f32;
    for (j, (name, i, v, text, note, bad)) in
        rows.into_iter().filter(|row| visible(row.1)).enumerate()
    {
        let y = y0 + 31. + j as f32 * pitch;
        let st = w.h.st[i];
        let io = matches!(i, hist::NET | hist::DISK);
        c.t(name, x, y, 20., DIM, Rail);
        if i == hist::IGPU {
            c.t("Radeon", x + 59., y, 16., DIM, Text);
            c.r(note, x + 172., y, 18., if bad { warn } else { INK }, Text);
            if let Some(bytes) = integrated.shared_bytes {
                c.r(shared_memory(bytes), x + 296., y, 15., DIM, Text);
            }
        } else if !io {
            c.r(
                note,
                x + if i == hist::MEM { 190. } else { 118. },
                y,
                18.,
                if bad { warn } else { INK },
                Text,
            );
            if i >= hist::GPU {
                let fan = w.s.gpus[i - hist::GPU]
                    .fan
                    .map_or("--".to_string(), |f| format!("{f}%"));
                c.r(format!("fan {fan}"), x + 195., y, 15., DIM, Text);
            } else if i == hist::CPU && w.s.cpu_temp > 0. {
                c.r("Ryzen", x + 195., y, 15., DIM, Text);
            }
            let prefix = if e.modeled[i] { "~" } else { "" };
            c.r(
                format!("{prefix}{:.0} W", e.watts[i]),
                x + 276.,
                y,
                18.,
                POWER,
                Text,
            );
        }
        c.r(text, r, y + 2., 29., if bad { warn } else { INK }, Head);
        // Every row shares the same toggle for the extra distribution marks.
        let ry = y + pitch - 39.;
        let hi = if io {
            hist::scale(i, st.max.max(v)).max(0.1)
        } else {
            100.
        };
        let py = |v: f32| ry - (pitch - 52.) * (hist::scale(i, v) / hi).clamp(0., 1.);
        let ser = w.h.series(i);
        for run in ser
            .iter()
            .enumerate()
            .collect::<Vec<_>>()
            .split(|p| p.1.is_none())
            .filter(|r| r.len() > 1)
        {
            let mut a: Vec<_> = run
                .iter()
                .map(|(k, v)| (x + full * *k as f32 / 95., py(v.unwrap())))
                .collect();
            let (first, last) = (a[0].0, a[a.len() - 1].0);
            a.extend([(last, ry), (first, ry)]);
            c.ops.push(Op::Area {
                pts: a,
                col: fade(s, 0x38),
            });
        }
        let (a, b) = (hist::scale(i, st.min), hist::scale(i, st.max));
        let sx = |v: f32| {
            x + (full - 8.)
                * if b - a > 1e-3 {
                    ((hist::scale(i, v) - a) / (b - a)).clamp(0., 1.)
                } else {
                    0.5
                }
        };
        c.b(x, ry, full, 1.5, 0x40FFFFFF);
        if have > 0 && (i != hist::IGPU || ser.iter().any(Option::is_some)) {
            c.b(sx(st.median) + 3., ry - 5., 2., 12., 0xD0FFFFFF);
            if w.statistics {
                c.b(sx(st.mean) + 3., ry - 7., 2., 16., 0xB0FFFFFF);
                c.b(sx(st.mode) + 2., ry - 1., 4., 4., 0xB0FFFFFF);
            }
        }
        if v < 0. {
            continue;
        }
        c.ops.push(Op::Tick {
            row: i,
            x: sx(v) + 1.,
            y: ry - 8.,
            col: if bad { warn } else { s },
        });
        if i < hist::NET {
            // Share the same 96 time buckets. Reconstruct only missing legacy samples.
            let watts = w.h.series(hist::WATTS + i);
            let mut pts = vec![];
            for (k, load) in ser.iter().enumerate() {
                if let Some(v) = watts[k].or_else(|| load.map(|u| w.c.power.estimate(i, u) as f32))
                {
                    pts.push((
                        x + full * k as f32 / 95.,
                        ry - (pitch - 52.) * (v / scale).min(1.),
                    ));
                } else if !pts.is_empty() {
                    c.ops.push(Op::Line {
                        pts: std::mem::take(&mut pts),
                        col: POWER,
                        w: 2.,
                    });
                }
            }
            if !pts.is_empty() {
                c.ops.push(Op::Line {
                    pts,
                    col: POWER,
                    w: 2.,
                });
            }
        }
    }

    let y = y0 + 484.;
    c.b(x, y - 6., 18., 2., POWER);
    c.t(format!("0-{scale:.0} W"), x + 25., y, 15., POWER, Rail);
    c.r("24h   /   ~ estimated", r, y, 15., DIM, Rail);
    c.b(x, y + 13., full, 1., 0x50ABCDEF);
    let tariff = &e.tariff;
    let rate = tariff.price.unwrap_or_default();
    let priced = tariff.price.is_some();
    let money = |value: String| if priced { value } else { "--".into() };
    let total = e.total();
    let wall = e.watts.iter().sum::<f64>();
    c.t("PC  /  SINCE BOOT", x, y + 46., 18., s, Rail);
    c.r(
        money(format!("~${:.2}", total * rate)),
        r,
        y + 48.,
        32.,
        INK,
        Head,
    );
    c.t(format!("~{wall:.0} W"), x, y + 74., 19., POWER, Text);
    c.r(format!("{total:.2} kWh"), x + 219., y + 74., 18., INK, Text);
    c.r(
        money(format!("${:.2}/day", wall * rate * 0.024)),
        r,
        y + 74.,
        18.,
        INK,
        Text,
    );
    // Keep accrued costs for disconnected cards in Other.
    let cards = w.s.gpus.len().min(2);
    let mut column = 0;
    for (i, name) in ["CPU", "RAM", "GPU0", "GPU1", "OTHER"]
        .into_iter()
        .enumerate()
    {
        if (2 + cards..4).contains(&i) {
            continue;
        }
        let xx = x + column as f32 * (full + 8.) / (3 + cards) as f32;
        column += 1;
        c.t(name, xx, y + 104., 16., DIM, Rail);
        let extra = if i == 4 {
            (2 + cards..4).map(|j| e.kwh(j)).sum()
        } else {
            0.
        };
        let value = (e.kwh(i) + extra) * rate;
        let money = if !priced {
            "--".into()
        } else if value > 0. && value < 0.01 {
            "<$0.01".into()
        } else {
            format!("${value:.2}")
        };
        let width = c.ink.width(&money, 19., Text);
        c.t(money, xx, y + 128., 19. * (70. / width).min(1.), INK, Text);
    }
    c.b(x, y + 142., full, 1., 0x50ABCDEF);
    if w.statistics {
        c.t(
            money(format!("{:.4} cents/kWh", rate * 100.)),
            x,
            y + 170.,
            17.,
            INK,
            Text,
        );
        c.r(
            format!("{:.1}h inferred", e.backfill_hours()),
            r,
            y + 170.,
            17.,
            DIM,
            Text,
        );
    } else {
        c.t("LIQUID", x, y + 170., 16., DIM, Rail);
        c.t("PUMP", x + 211., y + 170., 16., DIM, Rail);
        let (liquid, pump) = w.s.cooler.map_or(("--".into(), "--".into()), |a| {
            (format!("{:.1}\u{b0}C", a.liquid), format!("{} rpm", a.rpm))
        });
        c.r(liquid, x + 166., y + 170., 20., INK, Text);
        c.r(pump, r, y + 170., 20., INK, Text);
    }
    let label = tariff.display(w.statistics, w.l.streaming);
    let choice = tariff.next.as_ref().filter(|_| !w.l.streaming);
    let size = 16. * (full / c.ink.width(&label, 16., Text).max(1.)).min(1.);
    c.t(
        label,
        x,
        y + 196.,
        size,
        if choice.is_some() { POWER } else { DIM },
        Text,
    );
    if let Some(id) = choice {
        c.zones
            .push(([x, y + 175., full, 40.], Action::Utility(id.clone())));
    }
    c.zones.push((at, Action::Statistics));
}
