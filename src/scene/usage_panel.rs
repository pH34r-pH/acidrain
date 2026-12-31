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

// Use the Windows timezone rule for the reset date, including DST transitions.
fn local_clock(at: f64) -> Option<String> {
    use windows::Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTimeEx},
    };
    if !at.is_finite() || at <= 0. {
        return None;
    }
    let ticks = (at as u64)
        .checked_add(11_644_473_600)?
        .checked_mul(10_000_000)?;
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        FileTimeToSystemTime(&file, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTimeEx(None, &utc, &mut local).ok()?;
    }
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ][local.wMonth as usize - 1];
    Some(format!(
        "{month} {} {:02}:{:02}",
        local.wDay, local.wHour, local.wMinute
    ))
}

fn countdown(seconds: f64) -> String {
    if seconds <= 0. {
        return "due".into();
    }
    if seconds < 60. {
        return "in <1m".into();
    }
    let minutes = (seconds / 60.).floor() as u64;
    let hours = minutes / 60;
    match hours {
        0 => format!("in {minutes}m"),
        1..24 => format!("in {hours}h {:02}m", minutes % 60),
        _ => format!("in {}d {}h", hours / 24, hours % 24),
    }
}

// Keep both pieces legible even when four windows share a row.
pub(super) fn reset(c: &mut Rec, at: f64, now: f64, x: f32, y: f32, width: f32, color: u32) {
    let Some(clock) = local_clock(at) else { return };
    let remaining = countdown(at - now);
    let gap = 5.;
    let combined = c.ink.width(&clock, 16., Text) + c.ink.width(&remaining, 16., Text);
    let size = 16. * ((width - gap) / combined).min(1.);
    c.t(clock, x, y, size, DIM, Text);
    c.r(remaining, x + width, y, size, color, Text);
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
    if meters
        .iter()
        .any(|m| m.windows.iter().any(|v| v.resets_at > 0.))
    {
        c.t("Resets / local time", x + 292., y, 17., DIM, Text);
    }
    gear(c, r - 18., y - 9., accent);
    if page >= overview {
        return Some((page - overview) * 5);
    }
    c.r("28d totals", r - 295., y, 17., DIM, Rail);
    for (i, (m, windows)) in rows.iter().skip(page * 5).take(5).enumerate() {
        let y = y0 + 71. + i as f32 * 46.5;
        c.b(x, y - 19., r - x, 1., OFF);
        let stale = m.at > 0. && w.now - m.at > 1800.;
        c.t(
            c.fit(&m.name, 164., 24., Head),
            x,
            if stale { y + 1. } else { y + 10. },
            24.,
            INK,
            Head,
        );
        let start = x + 178.;
        let width = (r - 159. - start) / windows.len().max(3) as f32;
        if stale {
            c.t("stale", x, y + 23., 13., warn, Text);
        }
        for (j, v) in windows.iter().enumerate() {
            let bx = start + j as f32 * width;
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
            let value = if expired {
                "due".to_owned()
            } else {
                percent(v.used, used)
            };
            let (label_size, value_size) = if windows.len() == 4 {
                (15., 18.)
            } else {
                (17., 21.)
            };
            let available = width - 16. - c.ink.width(&value, value_size, Bold) - 6.;
            c.t(
                c.fit(&label, available, label_size, Text),
                bx,
                y,
                label_size,
                DIM,
                Text,
            );
            c.r(value, bx + width - 16., y, value_size, col, Bold);
            c.b(bx, y + 4., width - 16., 2., OFF);
            if !expired {
                reset(
                    c,
                    v.resets_at,
                    w.now,
                    bx,
                    y + 22.,
                    width - 16.,
                    if stale { DIM } else { INK },
                );
            }
            let level = if used { v.used } else { 100. - v.used };
            if !expired && level > 0. {
                c.b(
                    bx,
                    y + 4.,
                    (width - 16.) * (level / 100.).min(1.) as f32,
                    2.,
                    col,
                );
            }
        }
        if windows.is_empty() {
            c.t("tokens only", start, y + 10., 18., DIM, Text);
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
                y + 15. - h,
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
        c.r(total, r, y + 10., 21., INK, Rail);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countdown_boundaries() {
        assert_eq!(countdown(-1.), "due");
        assert_eq!(countdown(0.1), "in <1m");
        assert_eq!(countdown(60.), "in 1m");
        assert_eq!(countdown(3599.), "in 59m");
        assert_eq!(countdown(3600.), "in 1h 00m");
        assert_eq!(countdown(86399.), "in 23h 59m");
        assert_eq!(countdown(90000.), "in 1d 1h");
        assert!(local_clock(0.).is_none());
    }

    #[test]
    fn each_quota_has_its_own_clock_and_countdown() {
        let (c, mut p, h, s) = crate::demo::world();
        let ink = Ink::new(std::path::Path::new("fonts"), &c.text_font, &c.display_font).unwrap();
        let l = State::default();
        let now = crate::cfg::parse_time("2026-12-31T23:30:00Z").unwrap();
        p.meters.truncate(1);
        let m = &mut p.meters[0];
        m.at = now;
        m.windows = [(5., 4500.), (168., 190800.), (720., 0.), (24., -1.)]
            .into_iter()
            .map(|(hours, offset)| plan::Window {
                name: format!("{hours}h"),
                hours,
                resets_at: if offset == 0. { 0. } else { now + offset },
                ..Default::default()
            })
            .collect();
        let mut w = World {
            s: &s,
            h: &h,
            p: &p,
            l: &l,
            c: &c,
            now,
            off: 0,
            armed: false,
            statistics: false,
            usage_page: 0,
            group: None,
            left: false,
        };
        for (page, elapsed) in [(0, 0.), (0, 60.), (1, 60.)] {
            w.usage_page = page;
            w.now = now + elapsed;
            let mut rec = Rec {
                ink: &ink,
                ops: vec![],
                zones: vec![],
            };
            super::super::draw(Id::Limits, [0., 0., 980., 520.], &w, &mut rec);
            let labels: Vec<_> = rec
                .ops
                .iter()
                .filter_map(|op| match op {
                    Op::Text { s, .. } => Some(s.as_str()),
                    _ => None,
                })
                .collect();
            assert!(labels.contains(&local_clock(now + 190800.).unwrap().as_str()));
            assert!(labels.contains(&if elapsed == 0. {
                "in 2d 5h"
            } else {
                "in 2d 4h"
            }));
            if page == 0 {
                assert!(labels.contains(&local_clock(now + 4500.).unwrap().as_str()));
                assert!(labels.contains(&if elapsed == 0. {
                    "in 1h 15m"
                } else {
                    "in 1h 14m"
                }));
                assert!(labels.contains(&"due"));
                assert_eq!(labels.iter().filter(|s| s.starts_with("in ")).count(), 2);
            }
        }
    }
}
