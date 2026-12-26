//! Cyberspace as seen from this machine, generated on black.
//!
//! The powers are distant monuments. The only thing that changes on them is office light, which follows local working
//! hours. Around them, translucent slabs slide and fade: that is atmosphere and claims nothing. Everything lively is
//! real and ours: the outpost in front is this computer, and light moves only on roads it is actually using.
use crate::forms;
use crate::gfx::*;
use crate::world::{self, Nation, NATIONS};
use std::collections::HashMap;
use windows::Win32::Graphics::Gdi::HDC;

const TILE: i32 = 64;
/// The outpost: middle and ground line, in 5120x1440 design units
const HOME: (f32, f32) = (3640., 1286.);
/// Design-space columns the panorama may use. The gap is where monitor 2's left panel stands.
const SPANS: [(f32, f32); 2] = [(70., 2520.), (3030., 4400.)];

/// Levels are 0 to 1 against the last 24 hours. Loads and shares are plain fractions.
#[derive(Clone, Default)]
pub struct Flow {
    pub net: f32,
    pub net_in: f32,
    pub disk: f32,
    pub reads: f32,
    pub page: f32,
    pub threads: Vec<f32>,
    /// load and memory share of each GPU
    pub gpus: Vec<(f32, f32)>,
    pub memory: f32,
    pub low_memory: bool,
    /// chips above their safe temperature: CPU, then GPUs
    pub hot: [bool; 3],
    /// live connections by nation
    pub links: HashMap<&'static str, u32>,
}
#[derive(Clone, Copy)]
pub struct Colors {
    pub primary: u32,
    pub secondary: u32,
    pub warning: u32,
    /// 1 keeps house colors, 0 paints everyone in the theme's primary
    pub house: f32,
}

struct Lamp {
    at: u32,
    nation: u8,
    when: u8,
    /// color with the office dark, and what its light adds
    dark: [u8; 3],
    glow: [u8; 3],
}
/// A sliding sheet of light behind the skyline.
struct Slab {
    x: f32,
    w: f32,
    y: f32,
    len: f32,
    sway: f32,
    rate: [f32; 3],
    phase: [f32; 3],
    color: [f32; 3],
    /// passes in front of the monuments
    front: bool,
}
struct Road {
    nation: usize,
    /// screen x, y and scale
    pts: Vec<(f32, f32, f32)>,
}
struct Packet {
    road: usize,
    at: f32,
    speed: f32,
    inbound: bool,
}

pub struct City {
    w: i32,
    h: i32,
    s: f32,
    ox: f32,
    base: Dib,
    strip: std::cell::RefCell<Dib>,
    /// one bit per pixel: a monument stands here
    solid: Vec<u64>,
    lamps: Vec<Lamp>,
    /// which nation each rendered monument belongs to
    nations: Vec<u8>,
    /// painted scene: readings are light on the rig in the picture, not shapes of their own
    painted: bool,
    slabs: Vec<Slab>,
    slab_tiles: Vec<bool>,
    /// Where text sits, in design units
    quiet: Vec<[f32; 4]>,
    roads: Vec<Road>,
    packets: Vec<Packet>,
    rain: Vec<(f32, f32, f32)>,
    colors: Colors,
    t: f32,
    frame: usize,
    next_lamp: usize,
    seed: u32,
    now: Flow,
    /// running positions for the outpost's moving parts: GPUs, disk, network
    run: [f32; 4],
}

fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x45d9f3b);
    x ^= x >> 16;
    x = x.wrapping_mul(0x45d9f3b);
    x ^ x >> 16
}
fn rnd(s: &mut u32) -> f32 {
    *s = s.wrapping_add(0x9E3779B9);
    (hash(*s) & 0xFFFF) as f32 / 65535.
}
fn col(c: [f32; 3]) -> u32 {
    let b = |v: f32| (v * 255. + 0.5).clamp(0., 255.) as u32;
    b(c[0]) << 16 | b(c[1]) << 8 | b(c[2])
}
fn smooth(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

struct Site {
    nation: usize,
    x: f32,
    y: f32,
    scale: f32,
    yaw: f32,
    depth: f32,
}
struct Map {
    sites: Vec<Site>,
    /// where every hub is on the ground, for roads
    hubs: HashMap<&'static str, (f32, f32)>,
    places: HashMap<&'static str, world::Place>,
}

/// Places every monument. Left to right is compass order, cut at the emptiest direction; farther is higher and smaller.
fn lay_out(home: (f32, f32)) -> Map {
    let places = world::from_home(home);
    let mut metros: HashMap<&str, Vec<usize>> = HashMap::new();
    NATIONS.iter().enumerate().for_each(|(i, n)| metros.entry(n.hub).or_default().push(i));
    let mut order: Vec<&str> = metros.keys().copied().collect();
    order.sort_by(|a, b| places[a].bearing.total_cmp(&places[b].bearing));
    let gap = |i: usize| (places[order[i]].bearing - places[order[(i + order.len() - 1) % order.len()]].bearing).rem_euclid(360.);
    let cut = (0..order.len()).max_by(|a, b| gap(*a).total_cmp(&gap(*b))).unwrap();
    order.rotate_left(cut);

    // Distance is flattened, so far powers still read as shapes on the horizon.
    let depth = |hub: &str| ((1. + places[hub].ms).ln() / 4.2).clamp(0., 1.);
    let size = |n: &Nation, d: f32| 232. * (n.cap / 1000.).cbrt() * (1.12 - 0.40 * d);
    let mut row: Vec<(usize, f32, f32)> = vec![]; // nation, half width, extra gap before
    for hub in &order {
        let v = metros.get_mut(hub).unwrap();
        v.sort_by(|a, b| NATIONS[*b].cap.total_cmp(&NATIONS[*a].cap));
        // The largest stands in the middle, the rest alternate outward.
        let mut line = std::collections::VecDeque::new();
        v.iter().enumerate().for_each(|(i, n)| if i % 2 == 0 { line.push_back(*n) } else { line.push_front(*n) });
        for (i, n) in line.into_iter().enumerate() {
            row.push((n, size(&NATIONS[n], depth(hub)) * 0.62, if i == 0 { 60. } else { 0. }));
        }
    }
    let need: f32 = row.iter().map(|r| 2. * r.1 + r.2).sum();
    let have: f32 = SPANS.iter().map(|s| s.1 - s.0).sum();
    let k = have / need;
    let (mut span, mut x) = (0, SPANS[0].0);
    let mut sites = vec![];
    for (i, (n, half, before)) in row.into_iter().enumerate() {
        x += before * k + half * k;
        if x > SPANS[span].1 && span + 1 < SPANS.len() {
            span += 1;
            x = SPANS[span].0 + half * k;
        }
        let d = depth(NATIONS[n].hub);
        let near = i % 2 == 1; // neighbors stand at slightly different depths
        sites.push(Site { nation: n, x, y: 1060. - 190. * d + if near { 40. } else { 0. }, scale: size(&NATIONS[n], d), yaw: 0.42 * (hash(n as u32 * 77) % 100) as f32 / 50. - 0.42, depth: d - if near { 0.05 } else { 0. } });
        x += half * k;
    }
    // Hubs without a monument take their place between the ones around them.
    let mut known: Vec<(f32, f32)> = order.iter().enumerate().map(|(i, h)| {
        let xs: Vec<f32> = sites.iter().filter(|s| NATIONS[s.nation].hub == *h).map(|s| s.x).collect();
        ((places[h].bearing - places[order[0]].bearing).rem_euclid(360.) + i as f32 * 1e-3, xs.iter().sum::<f32>() / xs.len() as f32)
    }).collect();
    known.sort_by(|a, b| a.0.total_cmp(&b.0));
    let hubs = places.iter().map(|(h, p)| {
        let b = (p.bearing - places[order[0]].bearing).rem_euclid(360.);
        let i = known.iter().position(|k| k.0 >= b).unwrap_or(known.len());
        let x = match i {
            0 => known[0].1,
            i if i == known.len() => known[i - 1].1,
            i => known[i - 1].1 + (known[i].1 - known[i - 1].1) * (b - known[i - 1].0) / (known[i].0 - known[i - 1].0).max(1e-3),
        };
        (*h, (x, 1060. - 190. * depth(h) + 60.))
    }).collect();
    Map { sites, hubs, places }
}

impl City {
    /// `quiet` lists where text will sit, in design units. The scene falls into shadow there.
    pub fn new(side: usize, w: i32, h: i32, c: Colors, home: (f32, f32), quiet: &[[f32; 4]], bare: bool) -> windows::core::Result<City> {
        let plates = if bare { None } else { Plates::load(side, w, h) };
        // A painting is laid out for one place, so it brings its own.
        let map = lay_out(plates.as_ref().and_then(|p| p.home).unwrap_or(home));
        let s = h as f32 / 1440.;
        let ox = side as f32 * 2560.;
        // Both renders need the routes. Only the generated skyline needs the
        // supersampled monuments, reflections, ownership map and bloom.
        let mut roads = vec![];
        for t in &map.sites {
            let hub = NATIONS[t.nation].hub;
            let mut path = vec![(HOME.0 - 330., HOME.1 - 40.)];
            path.extend(map.places[hub].path.iter().filter(|p| p.0 != hub && map.places[p.0].ms > 0.5).map(|p| map.hubs[p.0]));
            path.push((t.x, t.y + 14.));
            let mut pts = vec![];
            for p in path.windows(2) {
                let ((x0, y0), (x1, y1)) = (p[0], p[1]);
                let n = ((x1 - x0).hypot(y1 - y0) / 3.).max(2.) as usize;
                for i in 0..n {
                    let k = i as f32 / n as f32;
                    let y = y0 + (y1 - y0) * (1. - (1. - k).powi(2)); // level out toward the horizon
                    pts.push(((x0 + (x1 - x0) * k - ox) * s, y * s, ((y - 700.) / 560.).clamp(0.25, 1.)));
                }
            }
            if pts.iter().any(|p| p.0 > 0. && p.0 < w as f32) {
                roads.push(Road { nation: t.nation, pts });
            }
        }
        let mut base = Dib::new(w, h)?;
        if let Some(p) = plates {
            return City::painted(p, (w, h, s, ox), c, &map, roads, base, quiet);
        }
        let theme = rgb(c.primary);
        let hue = |n: usize, i: usize| {
            let v = NATIONS[n].hues;
            let b = rgb(v[i.min(v.len() - 1)]);
            let l = 0.3 * b[0] + 0.59 * b[1] + 0.11 * b[2];
            mix(theme.map(|v| v * (0.5 + 0.5 * l)), b, c.house)
        };
        // Monuments are independent, so they are rendered side by side.
        let mut mine: Vec<&Site> = map.sites.iter().filter(|t| (t.x - ox).abs() < 2560. + 1.3 * t.scale && t.x - ox > -1.3 * t.scale).collect();
        mine.sort_by(|a, b| b.depth.total_cmp(&a.depth));
        let sprites: Vec<forms::Sprite> = std::thread::scope(|sc| {
            let jobs: Vec<_> = mine.iter().map(|t| sc.spawn(move || forms::render(NATIONS[t.nation].form, t.scale * s, t.yaw))).collect();
            jobs.into_iter().map(|j| j.join().expect("render")).collect()
        });

        let n = (w * h) as usize;
        let mut lit = vec![[0f32; 3]; n];
        let mut own = vec![0u8; n];
        let mut windows: Vec<(u32, u8, u8, f32)> = vec![];
        for (k, (t, sp)) in mine.iter().zip(&sprites).enumerate() {
            let (x0, y0) = (((t.x - ox) * s) as i32 - sp.cx as i32, (t.y * s) as i32 - sp.ground as i32);
            let air = 1. - 0.38 * t.depth; // distance dims
            let hues: [[f32; 3]; 4] = std::array::from_fn(|i| hue(t.nation, i));
            for (i, p) in sp.px.iter().enumerate().filter(|p| p.1.cover > 0.) {
                let (x, y) = (x0 + (i % sp.w) as i32, y0 + (i / sp.w) as i32);
                if x < 0 || x >= w || y < 0 || y >= h {
                    continue;
                }
                let j = (y * w + x) as usize;
                let add: [f32; 3] = std::array::from_fn(|c| (0..4).map(|m| p.light[m] * hues[m][c]).sum::<f32>() * air * 1.35);
                lit[j] = std::array::from_fn(|c| lit[j][c] * (1. - p.cover) + add[c]);
                if p.cover > 0.5 {
                    own[j] = k as u8 + 1;
                    if p.window > 0.2 {
                        windows.push((j as u32, k as u8 + 1, p.when, p.window * air));
                    }
                }
                // A faint reflection in the black water in front
                let yr = 2 * (t.y * s) as i32 - y + (3. * s) as i32;
                let far = (yr as f32 - t.y * s) / (150. * s);
                if yr < h && (0. ..1.).contains(&far) {
                    let r = &mut lit[(yr * w + x) as usize];
                    (0..3).for_each(|c| r[c] += add[c] * 0.20 * (1. - far).powi(2));
                }
            }
        }
        let mut solid = vec![0u64; n / 64 + 1];
        own.iter().enumerate().filter(|o| *o.1 != 0).for_each(|(i, _)| solid[i / 64] |= 1 << (i % 64));

        // Draw cables on the generated background only.
        let ours = rgb(c.secondary);
        for road in &roads {
            for (x, y, k) in &road.pts {
                for dx in 0..(3. * s).ceil() as i32 {
                    let (xi, yi) = (*x as i32 + dx, *y as i32);
                    if xi >= 0 && xi < w && yi >= 0 && yi < h && own[(yi * w + xi) as usize] == 0 {
                        let q = &mut lit[(yi * w + xi) as usize];
                        (0..3).for_each(|c| q[c] = q[c].max(ours[c] * (0.10 + 0.12 * k)));
                    }
                }
            }
        }
        bloom(&mut lit, w as usize, h as usize, s);
        base.px().iter_mut().zip(&lit).enumerate().for_each(|(i, (q, v))| {
            // Noise of less than one step keeps dark gradients from banding.
            let j = ((hash(i as u32) & 255) as f32 / 255. - 0.5) / 255.;
            let k = hush(quiet, (i % w as usize) as f32 / s, (i / w as usize) as f32 / s);
            *q = if *v == [0.; 3] { 0 } else { col(v.map(|v| v * k + j)) };
        });
        // Office light is warm, leaning to the house color
        let glow: Vec<[f32; 3]> = mine.iter().map(|t| mix([1., 0.86, 0.66], hue(t.nation, 0), 0.38)).collect();
        let byte = |v: [f32; 3], k: f32| v.map(|v| (v * k * 255.) as u8);
        let lamps: Vec<Lamp> = windows.into_iter().filter(|v| own[v.0 as usize] == v.1).map(|v| Lamp { at: v.0, nation: v.1 - 1, when: v.2, dark: byte(glow[v.1 as usize - 1], v.3 * 0.035), glow: byte(glow[v.1 as usize - 1], v.3 * 0.75) }).collect();
        let mut seed = side as u32 * 977 + 5;
        let mut slabs = vec![];
        for t in &mine {
            for i in 0..20usize {
                let mut r = || rnd(&mut seed);
                let k = t.scale;
                slabs.push(Slab {
                    x: (t.x - ox + (r() - 0.5) * 1.7 * k) * s,
                    w: (1.5 + 15. * r().powi(3)) * s,
                    y: (t.y - k * (0.4 + 1.9 * r())) * s,
                    len: k * (0.35 + 1.1 * r()) * s,
                    sway: k * (0.12 + 0.38 * r()) * s,
                    front: i % 4 == 0,
                    // One pass takes about half a minute to two minutes.
                    rate: [0.05 + 0.13 * r(), 0.03 + 0.06 * r(), 0.05 + 0.10 * r()],
                    phase: [r() * 6.3, r() * 6.3, r() * 6.3],
                    color: hue(t.nation, i % 4).map(|v| v * (if i % 4 == 0 { 0.16 } else { 0.42 }) * (1. - 0.35 * t.depth)),
                });
            }
        }
        let slab_tiles = slab_cover(&slabs, w, h);
        let mut city = City { w, h, s, ox, base, strip: Dib::new(w, TILE)?.into(), solid, lamps, nations: vec![], painted: false, slabs, slab_tiles, quiet: quiet.to_vec(), roads, packets: vec![], rain: vec![], colors: c, t: 0., frame: 0, next_lamp: 0, seed, now: Flow::default(), run: [0.; 4] };
        city.nations = mine.iter().map(|t| t.nation as u8).collect();
        let all = city.lamps.len();
        city.light(all, &mut []);
        Ok(city)
    }

    /// Builds the scene from a painted set instead of the geometry. Places, sizes and time zones stay the same.
    fn painted(mut p: Plates, (w, h, s, ox): (i32, i32, f32, f32), c: Colors, map: &Map, roads: Vec<Road>, mut base: Dib, quiet: &[[f32; 4]]) -> windows::core::Result<City> {
        // Each column belongs to the monument it is closest to, measured in that monument's own size.
        let owner: Vec<usize> = (0..w).map(|x| {
            let x = x as f32 / s + ox;
            (0..map.sites.len()).min_by(|a, b| ((map.sites[*a].x - x).abs() / map.sites[*a].scale).total_cmp(&((map.sites[*b].x - x).abs() / map.sites[*b].scale))).unwrap()
        }).collect();
        let theme = rgb(c.primary);
        let grade = |v: u32| {
            let v = rgb(v);
            let l = 0.3 * v[0] + 0.59 * v[1] + 0.11 * v[2];
            mix(theme.map(|t| t * l * 1.15), v, c.house)
        };
        let (dark, bright, mask) = (p.dark.px(), p.lit.px(), p.mask.px());
        let mut solid = vec![0u64; dark.len() / 64 + 1];
        let mut lamps = vec![];
        for (i, q) in base.px().iter_mut().enumerate() {
            let k = hush(quiet, (i as i32 % w) as f32 / s, (i as i32 / w) as f32 / s);
            let a = grade(dark[i]).map(|v| v * k);
            *q = col(a);
            if mask[i] & 255 > 110 {
                solid[i / 64] |= 1 << (i % 64);
            }
            let (x, y) = (i as i32 % w, i as i32 / w);
            // What the lit plate adds, if it is lamp light: warm and clearly brighter. The rest is brushwork.
            let b = grade(bright[i]).map(|v| v * k);
            let d: [f32; 3] = std::array::from_fn(|k| (b[k] - a[k]).max(0.));
            if d[0] > 0.05 && d[0] >= d[2] {
                let cell = (hash(((x / (7. * s).max(1.) as i32) as u32 * 7919) ^ ((y / (9. * s).max(1.) as i32) as u32 * 104729)) & 255) as u8;
                let byte = |v: [f32; 3]| v.map(|v| (v * 255.) as u8);
                lamps.push(Lamp { at: i as u32, nation: owner[x as usize] as u8, when: cell, dark: byte(a), glow: byte(d) });
            }
        }
        let mut seed = ox as u32 + 5;
        let ice = [0.80, 0.90, 1.];
        let slabs: Vec<Slab> = (0..110).map(|_| {
            let mut r = || rnd(&mut seed);
            let tall = 160. + 520. * r();
            Slab {
                x: r() * w as f32,
                w: (1. + 9. * r().powi(4)) * s,
                y: (330. + 420. * r()) * s,
                len: tall * s,
                sway: (40. + 150. * r()) * s,
                rate: [0.04 + 0.10 * r(), 0.03 + 0.05 * r(), 0.04 + 0.08 * r()],
                phase: [r() * 6.3, r() * 6.3, r() * 6.3],
                color: mix(ice, theme, 0.35 * r()).map(|v| v * (0.05 + 0.13 * r())),
                front: false,
            }
        }).collect();
        let slab_tiles = slab_cover(&slabs, w, h);
        let seen = lamps.len();
        let mut city = City { w, h, s, ox, base, strip: Dib::new(w, TILE)?.into(), solid, lamps, nations: map.sites.iter().map(|t| t.nation as u8).collect(), painted: true, slabs, slab_tiles, quiet: quiet.to_vec(), roads, packets: vec![], rain: vec![], colors: c, t: 0., frame: 0, next_lamp: 0, seed, now: Flow::default(), run: [0.; 4] };
        city.light(seen, &mut []);
        Ok(city)
    }

    /// Brings the next `n` office windows up to date with the hour, in turn.
    fn light(&mut self, n: usize, dirty: &mut [bool]) {
        if self.lamps.is_empty() {
            return;
        }
        let now = crate::cfg::AT.get().copied().unwrap_or_else(crate::cfg::now);
        let open: Vec<f32> = self.nations.iter().map(|n| world::office(NATIONS[*n as usize].hub, now)).collect();
        let (w, tw) = (self.w, (self.w + TILE - 1) / TILE);
        let px = self.base.px();
        for _ in 0..n.min(self.lamps.len()) {
            let l = &self.lamps[self.next_lamp];
            self.next_lamp = (self.next_lamp + 1) % self.lamps.len();
            // A window fades over the time it takes the share to pass it, which is many minutes.
            let on = smooth((open[l.nation as usize] - l.when as f32 / 255.) / 0.05 + 0.5);
            let [r, g, b] = [0, 1, 2].map(|i| (l.dark[i] as f32 + l.glow[i] as f32 * on).min(255.) as u32);
            let c = r << 16 | g << 8 | b;
            let q = &mut px[l.at as usize];
            if *q != c {
                *q = c;
                if !dirty.is_empty() {
                    let (x, y) = (l.at as i32 % w, l.at as i32 / w);
                    dirty[(y / TILE * tw + x / TILE) as usize] = true;
                }
            }
        }
    }

    /// The scene as it stands, into the top-left of `d`.
    pub fn tint(&self, d: &mut Dib, r: Px) {
        self.base.blit(d.dc, 0, 0, r.w, r.h, r.x, r.y);
    }
    pub fn show(&self, dc: HDC) {
        self.base.blit(dc, 0, 0, self.w, self.h, 0, 0);
    }

    /// Advances by `dt` seconds and redraws only what moved. `amount` scales the atmosphere, not the readings.
    pub fn animate(&mut self, dc: HDC, f: &Flow, dt: f32, amount: f32, skip: &[Px]) {
        let ease = |a: &mut f32, b: f32, k: f32| *a += (b - *a) * (dt * k).min(1.);
        let n = &mut self.now;
        for (a, b) in [(&mut n.net, f.net), (&mut n.net_in, f.net_in), (&mut n.disk, f.disk), (&mut n.reads, f.reads), (&mut n.page, f.page), (&mut n.memory, f.memory)] {
            ease(a, b, 1.5);
        }
        n.threads.resize(f.threads.len(), 0.);
        n.threads.iter_mut().zip(&f.threads).for_each(|(a, b)| ease(a, *b, 3.5));
        n.gpus.resize(f.gpus.len(), (0., 0.));
        n.gpus.iter_mut().zip(&f.gpus).for_each(|(a, b)| {
            ease(&mut a.0, b.0, 2.5);
            ease(&mut a.1, b.1, 2.5);
        });
        (n.hot, n.low_memory) = (f.hot, f.low_memory);
        if n.links != f.links {
            n.links.clone_from(&f.links);
        }
        let gpu = |i: usize| f.gpus.get(i).map_or(0., |g| g.0);
        self.run[0] += dt * (0.02 + 0.9 * gpu(0));
        self.run[1] += dt * (0.02 + 0.9 * gpu(1));
        self.run[2] += dt * (0.05 + 1.6 * f.disk * f.disk);
        self.run[3] += dt * (0.08 + 1.4 * f.net * f.net);
        self.t += dt;
        self.frame += 1;

        let (w, h, s) = (self.w, self.h, self.s);
        let tw = (w + TILE - 1) / TILE;
        let mut dirty = vec![false; self.slab_tiles.len()];
        // A full round of the windows takes about 20 seconds.
        self.light(self.lamps.len() / 300 + 1, &mut dirty);
        if amount > 0. && self.frame % 2 == 0 {
            dirty.iter_mut().zip(&self.slab_tiles).for_each(|(d, s)| *d |= *s);
        }
        let mark = |x: f32, y: f32, dirty: &mut Vec<bool>| {
            for (dx, dy) in [(-7., -7.), (7., -7.), (-7., 7.), (7., 7.)] {
                let (x, y) = ((x + dx) as i32, (y + dy) as i32);
                if x >= 0 && x < w && y >= 0 && y < h {
                    dirty[(y / TILE * tw + x / TILE) as usize] = true;
                }
            }
        };
        // Our traffic, on the roads this machine has open connections on. The rest leaves by the nearest hub.
        let (net, net_in) = (self.now.net, self.now.net_in);
        for p in &self.packets {
            let (x, y, _) = self.roads[p.road].pts[p.at as usize % self.roads[p.road].pts.len()];
            mark(x, y, &mut dirty);
        }
        let weight: Vec<f32> = self.roads.iter().map(|r| self.now.links.get(NATIONS[r.nation].name).map_or(0., |n| (*n as f32).sqrt())).collect();
        let total: f32 = weight.iter().sum();
        let want = if total > 0. { (4. + 90. * net * net) as usize } else { 0 };
        if self.packets.len() < want {
            let mut pick = rnd(&mut self.seed) * total;
            let road = weight.iter().position(|v| {
                pick -= v;
                *v > 0. && pick <= 0.
            });
            if let Some(road) = road {
                let inbound = rnd(&mut self.seed) < net_in;
                let len = self.roads[road].pts.len() as f32;
                self.packets.push(Packet { road, at: if inbound { len - 1. } else { 0. }, speed: 60. + 60. * rnd(&mut self.seed), inbound });
            }
        }
        for p in &mut self.packets {
            let pts = &self.roads[p.road].pts;
            let k = pts[(p.at as usize).min(pts.len() - 1)].2;
            p.at += p.speed * (0.6 + 1.2 * net) * k * dt * if p.inbound { -1. } else { 1. };
        }
        let roads = &self.roads;
        self.packets.retain(|p| p.at >= 0. && p.at < roads[p.road].pts.len() as f32);
        for p in &self.packets {
            let (x, y, _) = roads[p.road].pts[p.at as usize];
            mark(x, y, &mut dirty);
        }
        // Rain is this machine paging memory
        let drops = (48. * self.now.page * self.now.page) as usize;
        for d in &self.rain {
            mark(d.0, d.1, &mut dirty);
        }
        self.rain.truncate(drops);
        if self.rain.len() < drops {
            let d = (rnd(&mut self.seed) * w as f32, -10., (420. + 420. * rnd(&mut self.seed)) * s);
            self.rain.push(d);
        }
        for d in &mut self.rain {
            d.1 += d.2 * dt;
            if d.1 > h as f32 {
                (d.0, d.1) = (rnd(&mut self.seed) * w as f32, -10.);
            }
        }
        for d in &self.rain {
            mark(d.0, d.1, &mut dirty);
        }
        // The outpost is always live
        let hx = (HOME.0 - self.ox) * s;
        let (ox0, ox1, oy0, oy1) = ((hx - 440. * s) as i32, (hx + 440. * s) as i32, ((HOME.1 - 350.) * s) as i32, ((HOME.1 + if self.painted { 150. } else { 16. }) * s) as i32);
        if ox1 > 0 && ox0 < w {
            for ty in oy0 / TILE..=(oy1.min(h - 1)) / TILE {
                (ox0.max(0) / TILE..=ox1.min(w - 1) / TILE).for_each(|tx| dirty[(ty * tw + tx) as usize] = true);
            }
        }

        let sc = rgb(self.colors.secondary);
        let mut strip = self.strip.borrow_mut();
        let inside = |x: i32, y: i32| skip.iter().any(|r| x >= r.x && y >= r.y && x + TILE <= r.x + r.w && y + TILE <= r.y + r.h);
        for ty in 0..(h + TILE - 1) / TILE {
            let (y0, bh) = (ty * TILE, TILE.min(h - ty * TILE));
            let live = |tx: i32| tx < tw && dirty[(ty * tw + tx) as usize] && !inside(tx * TILE, y0);
            let mut tx = 0;
            while tx < tw {
                if !live(tx) {
                    tx += 1;
                    continue;
                }
                let x0 = tx * TILE;
                while live(tx) {
                    tx += 1;
                }
                let x1 = (tx * TILE).min(w);
                self.base.blit(strip.dc, x0, 0, x1 - x0, bh, x0, y0);
                let mut v = Canvas { px: strip.px(), w, x: (x0, x1), y: (y0, y0 + bh), solid: &self.solid };
                if amount > 0. {
                    self.slabs.iter().for_each(|b| slide(&mut v, b, self.t, amount, s, &self.quiet));
                }
                for p in &self.packets {
                    let pts = &self.roads[p.road].pts;
                    for back in 0..7 {
                        let i = p.at as i32 + back * if p.inbound { 1 } else { -1 };
                        let Some(q) = usize::try_from(i).ok().and_then(|i| pts.get(i)) else { continue };
                        let a = (1. - back as f32 / 7.) * (0.45 + 0.55 * q.2);
                        v.rect(q.0, q.1 - 0.5 * q.2, 3., 1. + q.2, |_| a, mix(sc, [1.; 3], if back == 0 { 0.7 } else { 0.15 }), true);
                    }
                }
                for d in &self.rain {
                    v.rect(d.0, d.1 - 16. * s, 1., 16. * s, |k| 0.15 * k, mix(sc, [1.; 3], 0.4), false);
                }
                if ox1 > x0 && ox0 < x1 && oy1 > y0 && oy0 < y0 + bh {
                    if self.painted {
                        self.rig(&mut v, hx, HOME.1 * s);
                    } else {
                        self.outpost(&mut v, hx, HOME.1 * s);
                    }
                }
                strip.blit(dc, x0, y0, x1 - x0, bh, x0, 0);
            }
        }
    }

    /// The painted rig, brought to life with light alone. Everything also shows in the water in front of it.
    fn rig(&self, v: &mut Canvas, cx: f32, gy: f32) {
        let (s, f) = (self.s, &self.now);
        let (us, warn) = (rgb(self.colors.secondary), rgb(self.colors.warning));
        let pale = mix(us, [1.; 3], 0.6);
        let t = self.t;
        // A lit strip with a soft halo, and its broken reflection
        let strip = |v: &mut Canvas, x: f32, top: f32, bw: f32, tall: f32, k: f32, c: [f32; 3]| {
            if k < 0.01 || tall < 1. {
                return;
            }
            v.rect(x - 5. * s, top - 4. * s, bw + 10. * s, tall + 4. * s, |q| 0.10 * k * (1. - (2. * q - 1.).powi(4)), c, false);
            v.rect(x, top, bw, tall, |q| k * (0.95 - 0.55 * q), mix(c, [1.; 3], 0.25), false);
            let dip = gy + 22. * s;
            for i in 0..7 {
                let y = dip + (gy - top) * 0.10 + i as f32 * 13. * s;
                let wave = (t * 0.9 + x * 0.05 + i as f32 * 1.7).sin();
                v.rect(x + wave * 3. * s, y, bw + 2. * s, 5. * s, |_| 0.20 * k * (1. - i as f32 / 7.) * (0.7 + 0.3 * wave), c, false);
            }
        };
        // Cores: one gap between the blades each, with its two threads side by side
        let cores = f.threads.len().div_ceil(2).max(2);
        let step = 414. * s / (cores - 1) as f32;
        let c = if f.hot[0] { warn } else { us };
        for (i, load) in f.threads.iter().enumerate() {
            let x = cx - 208. * s + (i / 2) as f32 * step + if i % 2 == 0 { -5.5 } else { 2.5 } * s;
            let tall = (5. + 205. * load) * s;
            strip(v, x, gy - 22. * s - tall, 3. * s, tall, 0.22 + 0.78 * load.sqrt(), c);
        }
        // GPUs: memory as a glow inside the slab, load as light climbing it
        for g in 0..2 {
            let Some((load, mem)) = f.gpus.get(g).copied() else { continue };
            let c = if f.hot[1 + g] { warn } else { us };
            let x = cx + if g == 0 { -290. } else { 252. } * s;
            let (bw, tall, foot) = (38. * s, 268. * s, gy - 16. * s);
            v.rect(x, foot - tall * mem, bw, tall * mem, |q| 0.10 + 0.13 * (1. - q), c, false);
            strip(v, x - 4. * s, foot - tall, 2. * s, tall, 0.18 + 0.5 * load, c);
            for i in 0..4 {
                let k = (self.run[g] * 0.6 + i as f32 / 4.).fract();
                let a = load.sqrt() * (k * 6.).min(1.) * ((1. - k) * 6.).min(1.);
                v.rect(x, foot - tall * k - 16. * s, bw, 32. * s, |q| 0.60 * a * (1. - (2. * q - 1.).abs()).powi(2), pale, false);
            }
        }
        // Memory: the waterline of the platform
        let c = if f.low_memory { warn } else { us };
        v.rect(cx - 326. * s, gy + 5. * s, 652. * s * f.memory, 2.5 * s, |_| 0.85, c, false);
        // One reflection only: the equalizer owns the water below it
        for i in 0..1 {
            let wave = (t * 0.7 + i as f32 * 2.1).sin();
            v.rect(cx - (326. - 6. * wave) * s, gy + (15. + 11. * i as f32) * s, 652. * s * f.memory, 3. * s, |_| 0.16 * (1. - i as f32 / 5.), c, false);
        }
        // Disk: reads slide out of the platters, writes slide in
        for i in 0..7 {
            let (x, y) = (cx + 332. * s, gy - (24. + 17. * i as f32) * s);
            let k = (self.run[2] * (0.5 + 0.13 * i as f32) + i as f32 * 0.37).fract();
            let k = if f.reads >= 0.5 { k } else { 1. - k };
            let a = f.disk * (k * 5.).min(1.) * ((1. - k) * 5.).min(1.);
            v.rect(x, y, 80. * s, 1.5 * s, |_| 0.14 + 0.2 * f.disk, us, false);
            v.rect(x + 62. * s * k, y - 1. * s, 18. * s, 3.5 * s, |_| a, pale, false);
        }
        // Network: lights climb the mast for uploads and come down it for downloads
        let mx = cx - 372. * s;
        for i in 0..6 {
            let k = (self.run[3] * 0.5 + i as f32 / 6.).fract();
            let up = (i as f32 + 0.5) / 6. > f.net_in;
            let y = gy - 320. * s * if up { k } else { 1. - k };
            let a = (0.10 + 0.90 * f.net) * (k * 5.).min(1.) * ((1. - k) * 5.).min(1.);
            v.rect(mx - 6. * s, y - 7. * s, 12. * s, 16. * s, |q| 0.25 * a * (1. - (2. * q - 1.).abs()), us, false);
            v.rect(mx - 1.5 * s, y, 3. * s, 4. * s, |_| a, pale, false);
        }
        strip(v, mx - 1. * s, gy - 330. * s, 2. * s, 5. * s, 0.35 + 0.6 * f.net, us);
    }

    /// This computer. Threads rise with load, GPU cores fill with memory and scan with load, the plinth is RAM,
    /// the platters are disk, and the mast is the network.
    fn outpost(&self, v: &mut Canvas, cx: f32, gy: f32) {
        let (s, f) = (self.s, &self.now);
        let (us, warn) = (rgb(self.colors.secondary), rgb(self.colors.warning));
        let pale = mix(us, [1.; 3], 0.55);
        // Threads, two rows deep
        let n = f.threads.len().max(1);
        let per = n.div_ceil(2);
        let step = 420. * s / per as f32;
        let c = if f.hot[0] { warn } else { us };
        for row in 0..2 {
            for (i, load) in f.threads.iter().enumerate().filter(|t| t.0 % 2 == 1 - row) {
                let x = cx - 210. * s + (i / 2) as f32 * step + if row == 0 { step * 0.5 } else { 0. };
                let foot = gy - if row == 0 { 30. * s } else { 8. * s };
                let (bw, tall) = (step * 0.58, (34. + 200. * load) * s);
                let dim = if row == 0 { 0.45 } else { 1. };
                // Black first, so the front row hides the back one
                v.wipe(x, foot - tall, bw, tall);
                v.rect(x, foot - tall, bw, tall, |k| dim * (0.05 + (0.20 + 0.45 * load) * (1. - k).powi(2)), c, false);
                v.rect(x, foot - tall, bw, 2.5 * s, |_| dim * (0.45 + 0.5 * load), mix(c, [1.; 3], 0.5), false);
                v.rect(x, foot - tall, 1.2 * s, tall, |k| dim * 0.28 * (1. - k), c, false);
            }
        }
        // GPUs
        for g in 0..2 {
            let Some((load, mem)) = f.gpus.get(g).copied() else { continue };
            let c = if f.hot[1 + g] { warn } else { us };
            let (bw, tall) = (58. * s, 292. * s);
            let x = cx + if g == 0 { -300. * s } else { 242. * s };
            let top = gy - 8. * s - tall;
            v.wipe(x, top, bw, tall);
            v.rect(x, top, bw, tall, |k| 0.03 + 0.05 * (1. - k), c, false);
            for (ex, ew) in [(x, 1.5 * s), (x + bw - 1.5 * s, 1.5 * s)] {
                v.rect(ex, top, ew, tall, |k| 0.45 * (1. - k) + 0.10, c, false);
            }
            v.rect(x, top, bw, 2. * s, |_| 0.55, c, false);
            let fill = tall * mem;
            v.rect(x + 8. * s, gy - 8. * s - fill, bw - 16. * s, fill, |k| 0.10 + 0.14 * (1. - k), c, false);
            for i in 0..5 {
                let k = (self.run[g] * 0.6 + i as f32 / 5.).fract();
                let y = gy - 8. * s - tall * k;
                let a = load.sqrt() * (k * 6.).min(1.) * ((1. - k) * 6.).min(1.);
                v.rect(x + 5. * s, y - 11. * s, bw - 10. * s, 22. * s, |q| 0.75 * a * (1. - (2. * q - 1.).abs()).powi(2), pale, false);
            }
        }
        // Memory: the ground everything stands on
        let c = if f.low_memory { warn } else { us };
        v.rect(cx - 330. * s, gy, 660. * s, 7. * s, |_| 0.12, c, false);
        v.rect(cx - 330. * s, gy, 660. * s * f.memory, 7. * s, |k| 0.75 - 0.35 * k, c, false);
        // Disk: reads slide out of the platters, writes slide in
        let way = f.reads >= 0.5;
        for i in 0..8 {
            let (x, y) = (cx + 326. * s, gy - (18. + 17. * i as f32) * s);
            v.rect(x, y, 84. * s, 7. * s, |k| 0.16 - 0.08 * k, us, false);
            let k = (self.run[2] * (0.5 + 0.13 * i as f32) + i as f32 * 0.37).fract();
            let k = if way { k } else { 1. - k };
            let a = f.disk * (k * 5.).min(1.) * ((1. - k) * 5.).min(1.);
            v.rect(x + 66. * s * k, y, 18. * s, 7. * s, |_| 0.9 * a, pale, false);
        }
        // Network: chevrons climb the mast for uploads and descend for downloads
        let mx = cx - 372. * s;
        v.rect(mx - 1. * s, gy - 330. * s, 2. * s, 330. * s, |k| 0.50 - 0.35 * k, us, false);
        for i in 0..7 {
            let k = (self.run[3] * 0.5 + i as f32 / 7.).fract();
            let up = (i as f32 + 0.5) / 7. > f.net_in;
            let y = gy - 320. * s * if up { k } else { 1. - k };
            let a = (0.12 + 0.85 * f.net) * (k * 5.).min(1.) * ((1. - k) * 5.).min(1.);
            let half = (7. + 15. * (1. - (gy - y) / (330. * s))) * s;
            v.rect(mx - half, y, 2. * half, 2.5 * s, |_| a, if up { pale } else { us }, false);
        }
    }
}

/// Lets bright things glow into the dark around them. Done once, when the scene is built.
fn bloom(lit: &mut [[f32; 3]], w: usize, h: usize, s: f32) {
    const D: usize = 4;
    let (sw, sh) = (w / D, h / D);
    let mut small = vec![[0f32; 3]; sw * sh];
    for (i, q) in small.iter_mut().enumerate() {
        for k in 0..D * D {
            let p = lit[(i / sw * D + k / D) * w + i % sw * D + k % D];
            (0..3).for_each(|c| q[c] += p[c] / (D * D) as f32);
        }
    }
    // Two sizes of glow: a tight halo and a wide haze
    let mut sum = vec![[0f32; 3]; sw * sh];
    for (radius, gain) in [((3. * s) as usize, 0.55), ((14. * s) as usize, 0.50)] {
        let r = radius.max(1);
        for _ in 0..2 {
            for (len, stride, lines, step) in [(sw, 1, sh, sw), (sh, sw, sw, 1)] {
                for l in 0..lines {
                    let line: Vec<[f32; 3]> = (0..len).map(|i| small[l * step + i * stride]).collect();
                    let mut run = [0f32; 3];
                    line.iter().take(r).for_each(|p| (0..3).for_each(|c| run[c] += p[c]));
                    for i in 0..len {
                        if i + r < len {
                            (0..3).for_each(|c| run[c] += line[i + r][c]);
                        }
                        if i > r {
                            (0..3).for_each(|c| run[c] -= line[i - r - 1][c]);
                        }
                        small[l * step + i * stride] = run.map(|v| v / (2 * r + 1) as f32);
                    }
                }
            }
        }
        sum.iter_mut().zip(&small).for_each(|(a, b)| (0..3).for_each(|c| a[c] += b[c] * gain));
    }
    for (i, q) in lit.iter_mut().enumerate() {
        let (x, y) = (((i % w) as f32 / D as f32 - 0.5).max(0.), ((i / w) as f32 / D as f32 - 0.5).max(0.));
        let (xi, yi) = ((x as usize).min(sw - 1), (y as usize).min(sh - 1));
        let (xj, yj) = ((xi + 1).min(sw - 1), (yi + 1).min(sh - 1));
        let (fx, fy) = (x.fract(), y.fract());
        for c in 0..3 {
            let top = sum[yi * sw + xi][c] * (1. - fx) + sum[yi * sw + xj][c] * fx;
            let low = sum[yj * sw + xi][c] * (1. - fx) + sum[yj * sw + xj][c] * fx;
            let v = top * (1. - fy) + low * fy;
            q[c] += if v > 0.003 { v } else { 0. };
        }
    }
}

/// A clipped, additive drawing surface over one strip of the screen.
struct Canvas<'a> {
    px: &'a mut [u32],
    w: i32,
    x: (i32, i32),
    y: (i32, i32),
    solid: &'a [u64],
}
impl Canvas<'_> {
    /// Adds light. `a` gives strength from top (0) to bottom (1). Edges are blended, so slow motion stays smooth.
    #[expect(clippy::too_many_arguments, reason = "pixel drawing primitive with explicit bounds and blend parameters")]
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, a: impl Fn(f32) -> f32, c: [f32; 3], behind: bool) {
        let (xa, xb) = ((x.floor() as i32).max(self.x.0), ((x + w).ceil() as i32).min(self.x.1));
        let (ya, yb) = ((y.floor() as i32).max(self.y.0), ((y + h).ceil() as i32).min(self.y.1));
        for yy in ya..yb {
            let cy = ((yy + 1) as f32).min(y + h) - (yy as f32).max(y);
            let k = a(((yy as f32 + 0.5 - y) / h).clamp(0., 1.)) * cy.clamp(0., 1.);
            if k < 0.002 {
                continue;
            }
            let v = c.map(|c| c * k * 255.);
            for xx in xa..xb {
                let i = (yy * self.w + xx) as usize;
                if behind && self.solid[i / 64] >> (i % 64) & 1 == 1 {
                    continue;
                }
                let cx = (((xx + 1) as f32).min(x + w) - (xx as f32).max(x)).clamp(0., 1.);
                let q = &mut self.px[((yy - self.y.0) * self.w + xx) as usize];
                let ch = |sh: u32, v: f32| ((*q >> sh & 255) + (v * cx) as u32).min(255) << sh;
                *q = ch(16, v[0]) | ch(8, v[1]) | ch(0, v[2]);
            }
        }
    }
    fn wipe(&mut self, x: f32, y: f32, w: f32, h: f32) {
        for yy in (y as i32).max(self.y.0)..((y + h) as i32).min(self.y.1) {
            let (a, b) = ((x as i32).max(self.x.0), ((x + w) as i32).min(self.x.1));
            if a < b {
                self.px[((yy - self.y.0) * self.w + a) as usize..((yy - self.y.0) * self.w + b) as usize].fill(0);
            }
        }
    }
}

/// How much light is left near text: 1 far away, falling smoothly to a fifth.
fn hush(quiet: &[[f32; 4]], x: f32, y: f32) -> f32 {
    let mut k = 1f32;
    for [qx, qy, qw, qh] in quiet {
        let d = (qx - x).max(x - qx - qw).max(0.).hypot((qy - y).max(y - qy - qh).max(0.));
        k = k.min(1. - 0.80 * smooth(1. - d / 260.));
    }
    k
}

/// The tiles a slab can ever touch
fn slab_cover(slabs: &[Slab], w: i32, h: i32) -> Vec<bool> {
    let tw = (w + TILE - 1) / TILE;
    let mut on = vec![false; (tw * ((h + TILE - 1) / TILE)) as usize];
    for b in slabs {
        let (y0, y1) = (b.y - b.len / 2. - 1.4 * b.sway, b.y + b.len / 2. + 1.4 * b.sway);
        for ty in (y0.max(0.) as i32 / TILE)..=(y1.clamp(0., h as f32 - 1.) as i32 / TILE) {
            for tx in (b.x.max(0.) as i32 / TILE)..=((b.x + b.w).clamp(0., w as f32 - 1.) as i32 / TILE) {
                on[(ty * tw + tx) as usize] = true;
            }
        }
    }
    on
}

/// A painted set for one monitor: the scene with offices dark, the same scene with offices lit, and what is solid.
struct Plates {
    dark: Dib,
    lit: Dib,
    mask: Dib,
    /// Where it was painted from, if `home.json` says so
    home: Option<(f32, f32)>,
}
impl Plates {
    fn load(side: usize, w: i32, h: i32) -> Option<Plates> {
        let dir = crate::cfg::dir().join("plates");
        let get = |kind: &str| load_cover(&dir.join(format!("{}-{kind}.png", ["left", "right"][side.min(1)])), (w, h), Px { x: 0, y: 0, w, h }).ok();
        let home = std::fs::read(dir.join("home.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
        Some(Plates { dark: get("dark")?, lit: get("lit")?, mask: get("mask")?, home })
    }
}

/// Slides one slab along its slow path and draws it, fading at both ends and over time.
fn slide(v: &mut Canvas, b: &Slab, t: f32, amount: f32, s: f32, quiet: &[[f32; 4]]) {
    if b.x > v.x.1 as f32 || b.x + b.w < v.x.0 as f32 {
        return;
    }
    let [p, q, r] = [0, 1, 2].map(|i| (t * b.rate[i] + b.phase[i]).sin());
    let y = b.y + b.sway * (p + 0.4 * q) - b.len / 2.;
    let a = smooth(0.5 + 0.75 * r) * amount;
    if a < 0.01 {
        return;
    }
    // Gone before it reaches any text
    let clear = |k: f32| ((hush(quiet, b.x / s, (y + b.len * k) / s) - 0.35) / 0.65).max(0.);
    v.rect(b.x, y, b.w, b.len, |k| a * (k * std::f32::consts::PI).sin().powi(2) * clear(k), b.color, !b.front);
    // The leading edge catches the light
    v.rect(b.x, y + b.len * 0.30, b.w, 1.5, |_| a * 1.2 * clear(0.3), b.color, !b.front);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn everyone_has_a_place_in_compass_order() {
        for home in [(47.91, -122.10), (34.05, -118.24), (51.5, -0.12), (35.7, 139.7)] {
            let m = lay_out(home);
            assert_eq!(m.sites.len(), NATIONS.len());
            assert!(m.sites.iter().all(|s| SPANS.iter().any(|r| s.x > r.0 - 60. && s.x < r.1 + 60.)), "{home:?}");
            assert!(m.sites.windows(2).all(|p| p[1].x > p[0].x));
        }
    }
    #[test]
    fn size_follows_market_cap_at_equal_distance() {
        let m = lay_out((34.05, -118.24));
        let of = |n: &str| m.sites.iter().find(|s| NATIONS[s.nation].name == n).unwrap().scale;
        assert!(of("Apple") > of("NVIDIA") && of("NVIDIA") > of("Intel"));
    }
}
