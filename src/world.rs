//! Where the AI powers are, how big they are, and how far away they are on the wire.
//!
//! The globe is warped around you: direction is the true compass bearing, and depth is one-way light time along a
//! simplified map of backbone fiber and submarine cables. Two companies are neighbors here if packets say so.
use std::collections::HashMap;

use crate::forms::Form;

/// Who is where, how big, and what their architecture is like. Names stay in the source; the scene never prints them.
pub struct Nation {
    pub name: &'static str,
    /// market cap or last valuation in billions of dollars
    pub cap: f32,
    pub hub: &'static str,
    pub form: Form,
    /// up to four house colors
    pub hues: &'static [u32],
}
// Snapshot of 26 December 2026. Listed caps from companiesmarketcap.com; OpenAI and Mistral are last rounds.
const fn n(name: &'static str, cap: f32, hub: &'static str, form: Form, hues: &'static [u32]) -> Nation {
    Nation { name, cap, hub, form, hues }
}
pub const NATIONS: &[Nation] = &[
    n("Apple", 5023., "Bay Area", Form::Ring, &[0xF2F4F8]),
    n("Alphabet", 3555., "Bay Area", Form::Arches, &[0x4C8DF6, 0xEA4B3C, 0xF9BC15, 0x35A853]),
    n("Microsoft", 3465., "Seattle", Form::Panes, &[0xF25A2A, 0x80BB10, 0x18A5F0, 0xFFBA10]),
    n("NVIDIA", 3404., "Bay Area", Form::Blades, &[0x76C800]),
    n("Amazon", 2965., "Seattle", Form::Spheres, &[0xAEBBD0, 0xFF9A10]),
    n("SpaceX", 2107., "Starbase", Form::Gantry, &[0xE4ECF4, 0x7C93AC]),
    n("Anthropic", 2099., "Bay Area", Form::Sunburst, &[0xE07A55, 0xF0E4D2]),
    n("Broadcom", 1906., "Bay Area", Form::Wave, &[0xE01836]),
    n("Meta", 1884., "Bay Area", Form::Loops, &[0x1674FF, 0x8FC0FF]),
    n("TSMC", 1805., "Hsinchu", Form::Wafer, &[0xF02A30, 0xC8D2DE]),
    n("Tesla", 1555., "Austin", Form::Tee, &[0xF01830, 0xD5DAE2]),
    n("OpenAI", 1250., "Bay Area", Form::Twist, &[0xE8F4EE]),
    n("Samsung", 893., "Seoul", Form::Trident, &[0x2C5CFF]),
    n("Micron", 860., "Boise", Form::Stack, &[0x8A5CFF, 0x40C8F0]),
    n("AMD", 796., "Bay Area", Form::Notch, &[0xF26A20, 0xE8EAEE]),
    n("SK Hynix", 620., "Seoul", Form::Leaves, &[0xF03A20, 0xFF9020]),
    n("Cisco", 525., "Bay Area", Form::Bars, &[0x18B4EA]),
    n("ASML", 518., "Eindhoven", Form::Lenses, &[0x3A58E8, 0xB478FF]),
    n("Palantir", 502., "Miami", Form::Orb, &[0xC4CBD4]),
    n("Tencent", 414., "Shenzhen", Form::Bridges, &[0x2A78F8, 0xE4EEFC]),
    n("Oracle", 377., "Austin", Form::Drums, &[0xE0301C]),
    n("Intel", 303., "Bay Area", Form::Dies, &[0x1488F0]),
    n("IBM", 269., "New York", Form::Stripes, &[0x2468F8]),
    n("Alibaba", 212., "Hangzhou", Form::Cradle, &[0xFF7010]),
    n("Arm", 198., "Cambridge", Form::Lattice, &[0x10C0D0]),
    n("SoftBank", 156., "Tokyo", Form::Beams, &[0xC8CCD2]),
    n("Mistral", 24., "Paris", Form::Steps, &[0xE82818, 0xFA5010, 0xFF8A08, 0xFFC810]),
];

/// Standard offset from UTC in hours, and whose daylight saving rules apply.
fn zone(hub: &str) -> (i64, u8) {
    match hub {
        "Boise" => (-7, 1),
        "Dallas" | "Austin" | "Starbase" | "Chicago" => (-6, 1),
        "New York" | "Virginia Beach" | "Miami" => (-5, 1),
        "Bude" | "Cambridge" => (0, 2),
        "Vendee" | "Paris" | "Eindhoven" => (1, 2),
        "Toucheng" | "Hsinchu" | "Shanghai" | "Hangzhou" | "Shenzhen" => (8, 0),
        "Shima" | "Tokyo" | "Busan" | "Seoul" => (9, 0),
        _ => (-8, 1),
    }
}
/// Local hour of the week at a hub, counted from Monday 00:00.
pub fn week_hour(hub: &str, utc: f64) -> f64 {
    let (off, rule) = zone(hub);
    let day = (utc / 86400.).floor() as i64;
    let (y, m, d) = crate::cfg::civil(day);
    let weekday = |day: i64| (day + 3).rem_euclid(7); // 0 is Monday
    let sunday = |m: i64, nth: i64| {
        let first = crate::cfg::days_from_civil(y, m, 1);
        first + (6 - weekday(first)).rem_euclid(7) + 7 * (nth - 1)
    };
    let last = |m: i64| {
        let end = crate::cfg::days_from_civil(y, m, 31);
        end - (weekday(end) + 1).rem_euclid(7)
    };
    let _ = (m, d);
    let summer = match rule {
        1 => (sunday(3, 2)..sunday(11, 1)).contains(&day),
        2 => (last(3)..last(10)).contains(&day),
        _ => false,
    };
    let local = utc + (off + summer as i64) as f64 * 3600.;
    (local / 3600. + 72.).rem_euclid(168.)
}
/// Share of office lights on. A few stay lit for whoever is on call.
pub fn office(hub: &str, utc: f64) -> f32 {
    let h = week_hour(hub, utc) as f32;
    let (day, hour) = ((h / 24.) as i32, h % 24.);
    let curve: [(f32, f32); 9] = [(0., 0.12), (5.5, 0.07), (7., 0.18), (9., 0.82), (12., 0.90), (17., 0.86), (19., 0.45), (22., 0.20), (24., 0.12)];
    let i = curve.windows(2).position(|w| hour <= w[1].0).unwrap_or(7);
    let ((a, x), (b, y)) = (curve[i], curve[i + 1]);
    let v = x + (y - x) * (hour - a) / (b - a);
    if day >= 5 { 0.06 + v * 0.13 } else { v }
}

const HUBS: &[(&str, f32, f32)] = &[
    ("Los Angeles", 34.05, -118.24),
    ("Bay Area", 37.40, -122.08),
    ("Oregon coast", 45.20, -123.96),
    ("Seattle", 47.62, -122.25),
    ("Boise", 43.60, -116.20),
    ("Dallas", 32.78, -96.80),
    ("Austin", 30.27, -97.74),
    ("Starbase", 25.99, -97.19),
    ("Chicago", 41.88, -87.63),
    ("New York", 40.90, -73.90),
    ("Virginia Beach", 36.85, -75.98),
    ("Miami", 25.90, -80.20),
    ("Bude", 50.83, -4.54),
    ("Vendee", 46.72, -1.95),
    ("Cambridge", 52.20, 0.12),
    ("Eindhoven", 51.42, 5.45),
    ("Paris", 48.86, 2.35),
    ("Shima", 34.33, 136.83),
    ("Tokyo", 35.68, 139.69),
    ("Busan", 35.18, 129.08),
    ("Seoul", 37.27, 127.20),
    ("Toucheng", 24.86, 121.82),
    ("Hsinchu", 24.78, 121.00),
    ("Shanghai", 30.90, 121.90),
    ("Hangzhou", 30.25, 120.17),
    ("Shenzhen", 22.54, 114.00),
];
/// Links, and whether they are under the sea. Real systems, reduced to one line each.
const LINKS: &[(&str, &str, bool)] = &[
    ("Los Angeles", "Bay Area", false),
    ("Bay Area", "Oregon coast", false),
    ("Oregon coast", "Seattle", false),
    ("Seattle", "Boise", false),
    ("Los Angeles", "Dallas", false),
    ("Dallas", "Austin", false),
    ("Austin", "Starbase", false),
    ("Dallas", "Chicago", false),
    ("Seattle", "Chicago", false),
    ("Chicago", "New York", false),
    ("Dallas", "Virginia Beach", false),
    ("Virginia Beach", "New York", false),
    ("Virginia Beach", "Miami", false),
    ("Los Angeles", "Toucheng", true), // PLCN
    ("Los Angeles", "Shima", true),    // JUPITER
    ("Oregon coast", "Shima", true),   // FASTER
    ("Oregon coast", "Busan", true),   // NCP
    ("Oregon coast", "Shanghai", true), // NCP
    ("New York", "Bude", true),        // Grace Hopper
    ("Virginia Beach", "Vendee", true), // Dunant
    ("Bude", "Cambridge", false),
    ("Bude", "Eindhoven", false),
    ("Vendee", "Paris", false),
    ("Shima", "Tokyo", false),
    ("Busan", "Seoul", false),
    ("Toucheng", "Hsinchu", false),
    ("Toucheng", "Shenzhen", true), // regional systems
    ("Shanghai", "Hangzhou", false),
];

fn km(a: (f32, f32), b: (f32, f32)) -> f32 {
    let (la, lb) = (a.0.to_radians(), b.0.to_radians());
    let d = (b.1 - a.1).to_radians();
    let h = ((lb - la) / 2.).sin().powi(2) + la.cos() * lb.cos() * (d / 2.).sin().powi(2);
    12742. * h.sqrt().asin()
}
/// Initial great-circle bearing in degrees, 0 is north.
fn bearing(a: (f32, f32), b: (f32, f32)) -> f32 {
    let (la, lb, d) = (a.0.to_radians(), b.0.to_radians(), (b.1 - a.1).to_radians());
    (d.sin() * lb.cos()).atan2(la.cos() * lb.sin() - la.sin() * lb.cos() * d.cos()).to_degrees().rem_euclid(360.)
}

pub struct Place {
    pub bearing: f32,
    /// one-way milliseconds in fiber
    pub ms: f32,
    /// hubs passed on the way, this one last, each with whether the link into it is under the sea
    pub path: Vec<(&'static str, bool)>,
}
/// Every hub as seen from `home` (latitude, longitude), by the shortest route over the links.
pub fn from_home(home: (f32, f32)) -> HashMap<&'static str, Place> {
    let at: HashMap<&str, (f32, f32)> = HUBS.iter().map(|h| (h.0, (h.1, h.2))).collect();
    let entry = HUBS.iter().min_by(|a, b| km(home, (a.1, a.2)).total_cmp(&km(home, (b.1, b.2)))).unwrap().0;
    let mut out: HashMap<&'static str, (f32, Vec<(&'static str, bool)>)> = HashMap::new();
    let mut open = vec![(km(home, at[entry]), vec![(entry, false)])];
    while let Some(i) = (0..open.len()).min_by(|a, b| open[*a].0.total_cmp(&open[*b].0)) {
        let (d, path) = open.swap_remove(i);
        let here = path.last().unwrap().0;
        if out.contains_key(here) {
            continue;
        }
        for (a, b, sea) in LINKS {
            let to = if *a == here { *b } else if *b == here { *a } else { continue };
            // Fiber never runs straight; land routes wander more than sea cables.
            let mut p = path.clone();
            p.push((to, *sea));
            open.push((d + km(at[here], at[to]) * if *sea { 1.1 } else { 1.35 }, p));
        }
        out.insert(here, (d, path));
    }
    out.into_iter().map(|(k, (d, path))| (k, Place { bearing: bearing(home, at[k]), ms: d / 204., path })).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distances_and_bearings() {
        let (la, ny) = ((34.05, -118.24), (40.71, -74.01));
        assert!((km(la, ny) - 3936.).abs() < 15., "{}", km(la, ny));
        assert!((bearing(la, ny) - 66.).abs() < 1.);
    }
    #[test]
    fn offices_keep_local_hours() {
        let at = |s: &str| crate::cfg::parse_time(s).unwrap();
        // Tuesday 15 December 2026, 10:00 in California, is 03:00 on Wednesday in Seoul.
        let t = at("2026-12-15T18:00:00Z");
        assert_eq!((week_hour("Bay Area", t), week_hour("Seoul", t)), (24. + 10., 48. + 3.));
        assert!(office("Bay Area", t) > 0.8 && office("Seoul", t) < 0.15);
        // Daylight saving: 18:00 UTC in July is 11:00 in California and 20:00 in Paris.
        let t = at("2026-07-15T18:00:00Z");
        assert_eq!((week_hour("Bay Area", t) % 24., week_hour("Paris", t) % 24.), (11., 20.));
        // Saturday noon is quiet everywhere that it is Saturday.
        assert!(office("Bay Area", at("2026-12-26T20:00:00Z")) < 0.2);
    }
    #[test]
    fn every_nation_is_reachable_and_asia_is_across_the_sea() {
        let w = from_home((34.05, -118.24));
        assert!(NATIONS.iter().all(|n| w.contains_key(n.hub)));
        assert!(w["Bay Area"].ms < 5. && w["Hsinchu"].ms > 50.);
        // From the Seattle area, the neighbors are Microsoft and Amazon, and the Bay is a day's drive south.
        let s = from_home((47.91, -122.10));
        assert!(s["Seattle"].ms < 0.5 && (170. ..190.).contains(&s["Bay Area"].bearing));
        assert!(w["Hsinchu"].path.iter().any(|p| p.1) && !w["Austin"].path.iter().any(|p| p.1));
    }
}
