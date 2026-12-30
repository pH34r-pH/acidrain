use super::*;

pub(super) fn period(v: &plan::Window) -> String {
    let h = v.hours;
    if h <= 0. {
        v.name.clone()
    } else if h < 1. {
        format!("{:.0}m", h * 60.)
    } else if h % 24. == 0. {
        format!("{:.0}d", h / 24.)
    } else {
        format!("{h}h")
    }
}

fn percent(used: f64, show_used: bool) -> String {
    let n = if show_used { used } else { 100. - used };
    format!("{:.0}%", n.clamp(0., 100.).round())
}

// All windows are reachable. Each overview page holds five rows and two quota cards.
pub(super) fn draw(c: &mut Rec, w: &World, at: [f32; 4]) -> Option<usize> {
    let [x0, y0, pw, _] = at;
    let (x, r) = (x0 + 34., x0 + pw - 34.);
    let (accent, warn) = (Config::color(&w.c.secondary), Config::color(&w.c.warning));
    let meters = &w.p.meters;
    let report = w.p.report.as_ref();
    let used = report.is_none_or(|p| p.used);
    let mut rows = vec![];
    for m in meters {
        if m.windows.is_empty() {
            rows.push((m, &m.windows[..]));
        } else {
            rows.extend(m.windows.chunks(4).map(|ws| (m, ws)));
        }
    }
    let groups = report.map_or(&[][..], |p| p.groups.as_slice());
    let cards: Vec<_> = groups
        .iter()
        .flat_map(|g| g.entries.chunks(3).map(move |slice| (g, slice)))
        .collect();
    let overview = if report.is_some() {
        rows.len().div_ceil(5).max(cards.len().div_ceil(2)).max(1)
    } else {
        0
    };
    let pages = overview + meters.len().div_ceil(5).max(1);
    let page = w.usage_page % pages;
    let next = (page + 1) % pages;
    let y = y0 + 38.;
    let title = if page >= overview {
        "Usage forecast"
    } else if used {
        "Usage  /  used"
    } else {
        "Usage  /  left"
    };
    let end = c.t(title, x, y, 26., INK, Head);
    if report.is_some_and(|p| p.offline || w.now - p.tokens_at > 1800.) {
        c.t("cached", end + 20., y, 18., warn, Rail);
    }
    if pages > 1 {
        let caption = if next >= overview {
            "Forecast"
        } else {
            "Usage"
        };
        c.r(format!("{caption}  >"), r - 68., y, 21., accent, Bold);
        c.r(
            format!("{}/{}", page + 1, pages),
            r - 205.,
            y,
            17.,
            DIM,
            Rail,
        );
        c.zones
            .push(([x, y0 + 3., pw - 138., 48.], Action::Usage(next)));
    }
    gear(c, r - 18., y - 9., accent);
    if page >= overview {
        return Some((page - overview) * 5);
    }
    c.r("28d totals", r - 300., y, 17., DIM, Rail);
    for (i, (m, windows)) in rows.iter().skip(page * 5).take(5).enumerate() {
        let y = y0 + 80. + i as f32 * 46.;
        c.b(x, y - 28., r - x, 1., OFF);
        c.t(c.fit(&m.name, 182., 25., Head), x, y, 25., INK, Head);
        let stale = m.at > 0. && w.now - m.at > 1800.;
        let width = 138.;
        for (j, v) in windows.iter().enumerate() {
            let bx = x + 199. + j as f32 * width;
            let mut label = period(v);
            if m.windows
                .iter()
                .any(|other| other.hours == v.hours && other.name != v.name)
            {
                let family = v.name.split_whitespace().next().unwrap_or("");
                if !matches!(family, "Session" | "Weekly" | "Monthly") {
                    label = format!("{family} {label}");
                }
            }
            let expired = v.resets_at > 0. && v.resets_at <= w.now;
            let col = if expired || stale {
                DIM
            } else if v.used >= 95. {
                warn
            } else {
                accent
            };
            c.t(c.fit(&label, width - 63., 17., Text), bx, y, 17., DIM, Text);
            c.r(
                if expired {
                    "due".to_owned()
                } else {
                    percent(v.used, used)
                },
                bx + width - 16.,
                y,
                21.,
                col,
                Bold,
            );
            c.b(bx, y + 8., width - 16., 2., OFF);
            let level = if used { v.used } else { 100. - v.used };
            if !expired && level > 0. {
                c.b(
                    bx,
                    y + 8.,
                    (width - 16.) * (level / 100.).min(1.) as f32,
                    2.,
                    col,
                );
            }
        }
        if windows.is_empty() {
            c.t("tokens only", x + 199., y, 18., DIM, Text);
        } else if stale && windows.len() < 4 {
            c.t(
                "stale",
                x + 199. + windows.len() as f32 * width,
                y,
                17.,
                warn,
                Rail,
            );
        }
        let top = m.tokens.iter().copied().fold(1., f64::max);
        for (day, n) in m
            .tokens
            .iter()
            .take(28)
            .enumerate()
            .filter(|(_, n)| **n > 0.)
        {
            let h = (25. * n / top).max(2.) as f32;
            c.b(
                r - 157. + day as f32 * 2.6,
                y + 5. - h,
                1.8,
                h,
                fade(accent, 185),
            );
        }
        let total = if m.tokens.is_empty() {
            String::from("-")
        } else {
            plan::short(m.tokens.iter().sum())
        };
        c.r(total, r, y, 21., INK, Rail);
    }
    for (i, (group, entries)) in cards.iter().skip(page * 2).take(2).enumerate() {
        let left = x + i as f32 * 464.;
        let y = y0 + 314.;
        let old = group.stale || (group.at > 0. && w.now - group.at > 1800.);
        c.b(left, y - 28., 444., 1., OFF);
        let name = if old {
            format!("Cached / {}", group.title)
        } else {
            group.title.clone()
        };
        c.t(
            c.fit(&name, 440., 21., Bold),
            left,
            y,
            21.,
            if old { warn } else { accent },
            Bold,
        );
        c.t(
            c.fit(&group.account, 442., 16., Text),
            left,
            y + 23.,
            16.,
            DIM,
            Text,
        );
        for (j, (label, val)) in entries.iter().enumerate() {
            let y = y + 54. + j as f32 * 31.;
            let compact = label
                .split_once(" (")
                .filter(|(_, suffix)| suffix.ends_with(" calls)"))
                .map_or(label.as_str(), |(before, _)| before)
                .replace(" usage cap", "")
                .replace(" tighter", "");
            c.t(c.fit(&compact, 377., 19., Text), left, y, 19., INK, Text);
            c.r(percent(*val, used), left + 440., y, 19., DIM, Rail);
        }
    }
    if rows.is_empty() && cards.is_empty() {
        c.t("No usage reported", x, y0 + 90., 23., DIM, Text);
    }
    let y = y0 + 490.;
    c.b(x, y - 31., r - x, 1., OFF);
    c.t("API $/day", x, y, 19., DIM, Rail);
    for (i, n) in SPANS.iter().enumerate() {
        let value = meters
            .iter()
            .flat_map(|m| m.usd.iter().rev().take(*n))
            .sum::<f64>()
            / *n as f64;
        let at = x + 160. + i as f32 * 190.;
        c.t(format!("{n}d"), at, y, 17., DIM, Rail);
        c.r(
            format!("${}", thousands(value.round() as u32)),
            at + 160.,
            y,
            21.,
            INK,
            Bold,
        );
    }
    None
}
