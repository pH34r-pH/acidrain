//! Where the AI powers are, how big they are, and how far away they are on the wire.
//!
//! The globe is warped around you: direction is the true compass bearing, and depth is one-way light time along a
//! simplified map of backbone fiber and submarine cables. Two companies are neighbors here if packets say so.
use std::collections::HashMap;

/// name, market cap or last valuation in billions of dollars, home hub
pub struct Nation {
    pub name: &'static str,
    pub cap: f32,
    pub hub: &'static str,
}
// Snapshot of 26 December 2026. Listed caps from companiesmarketcap.com; OpenAI and Mistral are last rounds.
const fn n(name: &'static str, cap: f32, hub: &'static str) -> Nation {
    Nation { name, cap, hub }
}
pub const NATIONS: &[Nation] = &[
    n("Apple", 5023., "Bay Area"),
    n("Alphabet", 3555., "Bay Area"),
    n("Microsoft", 3465., "Seattle"),
    n("NVIDIA", 3404., "Bay Area"),
    n("Amazon", 2965., "Seattle"),
    n("SpaceX", 2107., "Starbase"),
    n("Anthropic", 2099., "Bay Area"),
    n("Broadcom", 1906., "Bay Area"),
    n("Meta", 1884., "Bay Area"),
    n("TSMC", 1805., "Hsinchu"),
    n("Tesla", 1555., "Austin"),
    n("OpenAI", 1250., "Bay Area"),
    n("Samsung", 893., "Seoul"),
    n("Micron", 860., "Boise"),
    n("AMD", 796., "Bay Area"),
    n("SK Hynix", 620., "Seoul"),
    n("Cisco", 525., "Bay Area"),
    n("ASML", 518., "Eindhoven"),
    n("Palantir", 502., "Miami"),
    n("Tencent", 414., "Shenzhen"),
    n("Oracle", 377., "Austin"),
    n("Intel", 303., "Bay Area"),
    n("IBM", 269., "New York"),
    n("Alibaba", 212., "Hangzhou"),
    n("Arm", 198., "Cambridge"),
    n("SoftBank", 156., "Tokyo"),
    n("Mistral", 24., "Paris"),
];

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
    fn every_nation_is_reachable_and_asia_is_across_the_sea() {
        let w = from_home((34.05, -118.24));
        assert!(NATIONS.iter().all(|n| w.contains_key(n.hub)));
        assert!(w["Bay Area"].ms < 5. && w["Hsinchu"].ms > 50.);
        assert!(w["Hsinchu"].path.iter().any(|p| p.1) && !w["Austin"].path.iter().any(|p| p.1));
    }
}
