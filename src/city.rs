//! The city, generated on black from `world`. Nothing here is a picture: every lit window and moving light has a state.
//!
//! Nations are districts. Ground area is proportional to market cap and height to its square root. Streets and cables
//! are the network, windows are disk activity, rain is memory paging. The small cluster up front is this machine:
//! one tower per CPU thread and per GPU, lit from the ground up by load.
use crate::gfx::*;
use crate::world::{self, NATIONS};
use std::collections::HashMap;
use windows::Win32::Graphics::Gdi::HDC;

const TILE: i32 = 64;
const MASK: usize = 2047;
const HORIZON: f32 = 300.;
/// Pixels per unit at distance one, and the same times camera height
const F: f32 = 1500.;
const DROP: f32 = 6600.;
const HOME: (f32, f32) = (3740., 7.6);

/// Each value is 0 to 1 against the last 24 hours, except the shares and loads.
#[derive(Clone, Default)]
pub struct Flow {
    pub net: f32,
    pub net_in: f32,
    pub disk: f32,
    pub reads: f32,
    pub page: f32,
    pub threads: Vec<f32>,
    pub gpus: Vec<f32>,
    /// chips above their safe temperature: CPU, then GPUs
    pub hot: [bool; 3],
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Nation,
    Thread(u8),
    Gpu(u8),
}
struct Face {
    /// left, right, front, depth, height, center of its district on screen
    b: [f32; 6],
    kind: Kind,
    tone: f32,
    seed: u32,
}
struct Win {
    x: i16,
    y: i16,
    w: u8,
    h: u8,
    /// height within its building, 0 to 255
    up: u8,
    kind: Kind,
    tone: f32,
    seed: u32,
    block: u32,
}
struct Route {
    /// screen x, screen y, scale
    pts: Vec<(f32, f32, f32)>,
    weight: f32,
}
struct Car {
    route: usize,
    at: f32,
    speed: f32,
    inbound: bool,
    was: (i32, i32),
}
struct Drop_ {
    x: f32,
    y: f32,
    v: f32,
}
#[derive(Clone, Copy)]
pub struct Colors {
    pub primary: u32,
    pub secondary: u32,
    pub warning: u32,
}

pub struct City {
    w: i32,
    h: i32,
    base: Dib,
    strip: Dib,
    /// one bit per pixel: a building stands here, so street light behind it is hidden
    solid: Vec<u64>,
    wins: Vec<Vec<Win>>,
    routes: Vec<Route>,
    cars: Vec<Car>,
    rain: Vec<Drop_>,
    packet: Vec<f32>,
    colors: Colors,
    t: f32,
    frame: usize,
    seed: u32,
    now: Flow,
}

fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x45d9f3b);
    x ^= x >> 16;
    x = x.wrapping_mul(0x45d9f3b);
    x ^ x >> 16
}
fn unit(x: u32) -> f32 {
    (hash(x) & 0xFFFF) as f32 / 65535.
}
fn rnd(s: &mut u32) -> f32 {
    *s = s.wrapping_add(0x9E3779B9);
    unit(*s)
}
fn col(c: [f32; 3], k: f32) -> u32 {
    let b = |v: f32| (v * k * 255.).clamp(0., 255.) as u32;
    b(c[0]) << 16 | b(c[1]) << 8 | b(c[2])
}
fn depth(ms: f32) -> f32 {
    5. + 4.2 * (1. + ms).ln()
}
fn ground(z: f32) -> f32 {
    HORIZON + DROP / z
}

/// Rectangles inside `r` with areas in proportion to `v`, which must be sorted from large to small.
fn treemap(v: &[f32], r: [f32; 4], out: &mut Vec<[f32; 4]>) {
    if v.len() <= 1 {
        out.extend(v.iter().map(|_| r));
        return;
    }
    // Split where the halves are most even, across the longer side.
    let total: f32 = v.iter().sum();
    let (mut k, mut acc) = (0, 0.);
    while k + 1 < v.len() && (k == 0 || acc + v[k] / 2. < total / 2.) {
        acc += v[k];
        k += 1;
    }
    let s = acc / total;
    let [x, z, w, d] = r;
    if w >= d {
        treemap(&v[..k], [x, z, w * s, d], out);
        treemap(&v[k..], [x + w * s, z, w * (1. - s), d], out);
    } else {
        treemap(&v[..k], [x, z + d * (1. - s), w, d * s], out);
        treemap(&v[k..], [x, z, w, d * (1. - s)], out);
    }
}

struct Plan {
    faces: Vec<Face>,
    routes: Vec<(Vec<(f32, f32)>, f32, bool)>,
    lots: Vec<([f32; 4], f32)>,
    glow: Vec<(f32, f32, f32, f32)>,
    /// x, z to x, z, and the district's center
    streets: Vec<(f32, f32, f32, f32, f32)>,
    labels: Vec<(f32, f32, String, String, f32)>,
}

/// Lays out the whole panorama in 5120x1440 design units. `traffic` weighs routes by nation.
fn lay_out(home: (f32, f32), threads: usize, traffic: &HashMap<String, f32>) -> Plan {
    let places = world::from_home(home);
    let mut metros: HashMap<&str, Vec<&world::Nation>> = HashMap::new();
    NATIONS.iter().for_each(|n| metros.entry(n.hub).or_default().push(n));
    let sum = |v: &Vec<&world::Nation>| v.iter().map(|n| n.cap).sum::<f32>();
    let focus = metros.iter().max_by(|a, b| sum(a.1).total_cmp(&sum(b.1))).unwrap().0;
    let north = places[focus].bearing;
    // Bearings keep their order. The biggest metro sits mid-left, and the rest spread to both sides.
    let across = |hub: &str| {
        let d = (places[hub].bearing - north + 100.).rem_euclid(360.) - 100.;
        1330. + d.signum() * if d < 0. { d.abs().powf(0.72) * 150. } else { d.powf(0.62) * 132. }
    };
    let spot = |hub: &str| (across(hub), depth(places[hub].ms));

    let mut p = Plan { faces: vec![], routes: vec![], lots: vec![], glow: vec![], streets: vec![], labels: vec![] };
    let mut names: Vec<_> = metros.keys().copied().collect();
    names.sort();
    for hub in names {
        let mut v = metros[hub].clone();
        v.sort_by(|a, b| b.cap.total_cmp(&a.cap));
        let (gx, zc) = spot(hub);
        let area = sum(&v) / 1000. * 1.9;
        let (w, d) = ((area * 2.1).sqrt(), (area / 2.1).sqrt());
        let z0 = zc - d / 2.;
        p.glow.push((gx, ground(zc), F * w / zc, (sum(&v) / 19000.).sqrt()));
        let mut lots = vec![];
        treemap(&v.iter().map(|n| n.cap).collect::<Vec<_>>(), [-w / 2., z0, w, d], &mut lots);
        // Low sprawl around the powers, belonging to none of them
        let (sw, sd, c) = (w * 1.55 + 0.8, d * 1.30 + 0.5, 0.24);
        for i in 0..(sw / c) as i32 {
            for j in 0..(sd / c) as i32 {
                let k = hash((i * 7349 + j * 91193) as u32 ^ gx as u32);
                let (bx, bz) = (-sw / 2. + i as f32 * c, z0 - 0.1 + j as f32 * c);
                let edge = (2. * bx / sw).abs().max(bz - z0 - d);
                if (bx > -w / 2. - c && bx < w / 2. && bz < z0 + d) || bz < 3. || unit(k) < 0.25 + 0.6 * edge {
                    continue;
                }
                p.faces.push(Face { b: [bx + 0.03, bx + c - 0.04, bz + 0.03, c - 0.08, 0.05 + 0.26 * unit(k ^ 3).powi(3), gx], kind: Kind::Nation, tone: 0.7, seed: k });
            }
        }
        for (n, lot) in v.iter().zip(&lots) {
            let [x, z, lw, ld] = *lot;
            p.lots.push((*lot, gx));
            let gap = (0.07 * lw.min(ld)).min(0.13);
            let (x, z, lw, ld) = (x + gap, z + gap, lw - 2. * gap, ld - 2. * gap);
            let seed = n.name.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
            let cell = 0.27f32.min(lw.min(ld) / 3.);
            let (nx, nz) = ((lw / cell).round().max(1.) as i32, (ld / cell).round().max(1.) as i32);
            let (cw, cd) = (lw / nx as f32, ld / nz as f32);
            let top = 1.62 * (n.cap / 1000.).sqrt();
            let tone = 0.75 + 0.5 * unit(seed);
            // The seat of government: tallest, in the middle, stepped
            let (sx, sz) = ((hash(seed) % nx as u32) as i32 / 2 + nx / 4, nz / 2);
            for i in 0..nx {
                for j in 0..nz {
                    let k = seed.wrapping_add((i * 7919 + j * 104729) as u32);
                    let far = (((i - sx) as f32 / nx as f32).powi(2) + ((j - sz) as f32 / nz as f32).powi(2)).sqrt();
                    let seat = i == sx && j == sz;
                    // A steep falloff from the seat gives each nation a skyline you can tell apart from its neighbors'.
                    let h = if seat { top } else { top * (0.07 + (0.10 + 0.62 * unit(k).powi(2)) * (1.1 - 1.5 * far).max(0.12)) };
                    let m = 0.10 + 0.10 * unit(k ^ 5);
                    let (bx, bz, bw, bd) = (x + (i as f32 + m) * cw, z + (j as f32 + m) * cd, cw * (1. - 2. * m), cd * (1. - 2. * m));
                    let mut tier = |bx: f32, bz: f32, bw: f32, bd: f32, h: f32| p.faces.push(Face { b: [bx, bx + bw, bz, bd, h, gx], kind: Kind::Nation, tone, seed: k });
                    if seat || (h > top * 0.4 && unit(k ^ 9) > 0.5) {
                        tier(bx, bz, bw, bd, h * 0.68);
                        tier(bx + bw * 0.17, bz + bd * 0.17, bw * 0.66, bd * 0.66, h * 0.88);
                        tier(bx + bw * 0.36, bz + bd * 0.36, bw * 0.28, bd * 0.28, h);
                    } else {
                        tier(bx, bz, bw, bd, h);
                    }
                    if seat {
                        let (cx, cz) = (bx + bw / 2., bz + bd / 2.);
                        let cap = if n.cap >= 1000. { format!("${:.1}T", n.cap / 1000.) } else { format!("${:.0}B", n.cap) };
                        p.labels.push((gx + F * cx / cz, ground(cz) - F * h / cz, n.name.into(), cap, n.cap));
                    }
                }
            }
            // Streets between the blocks
            for i in 1..nx {
                p.streets.push((x + i as f32 * cw, z, x + i as f32 * cw, z + ld, gx));
            }
            for j in 1..nz {
                p.streets.push((x, z + j as f32 * cd, x + lw, z + j as f32 * cd, gx));
            }
            // Route: home, along the wire hub by hub, then up the street beside the district
            let mut path = vec![HOME];
            for (h, _) in places[hub].path.iter().filter(|h| places[h.0].ms > 0.5) {
                path.push(if *h == hub { (gx + F * (lot[0] + 0.02) / z0, z0 - 0.35) } else { spot(h) });
            }
            path.push((gx + F * lot[0] / (lot[1] + 0.01), lot[1]));
            path.push((gx + F * lot[0] / (lot[1] + lot[3]), lot[1] + lot[3]));
            let sea = places[hub].path.iter().any(|h| h.1);
            p.routes.push((path, 0.25 + (n.cap / 5000.).sqrt() * 0.5 + traffic.get(n.name).copied().unwrap_or(0.) * 9., sea));
        }
    }
    // This machine: threads in two rows between two GPUs
    let (gx, z) = HOME;
    let per = threads.div_ceil(2).max(1);
    let step = 1.9 / per as f32;
    for i in 0..threads {
        let (c, r) = ((i / 2) as f32, (i % 2) as f32);
        p.faces.push(Face { b: [-0.95 + (c + 0.14) * step, -0.95 + (c + 0.86) * step, z + r * 0.3, 0.16, 0.42 + 0.16 * r, gx], kind: Kind::Thread(i as u8), tone: 1., seed: i as u32 });
    }
    for (g, x) in [(0u8, -1.42), (1, 1.10)] {
        p.faces.push(Face { b: [x, x + 0.32, z + 0.05, 0.3, 0.95, gx], kind: Kind::Gpu(g), tone: 1., seed: 900 + g as u32 });
    }
    p
}

impl City {
    pub fn new(side: usize, w: i32, h: i32, c: Colors, ink: &Ink, home: (f32, f32), threads: usize, traffic: &HashMap<String, f32>) -> windows::core::Result<City> {
        let mut plan = lay_out(home, threads, traffic);
        let s = h as f32 / 1440.;
        let ox = side as f32 * 2560.;
        let (sx, sy) = (|x: f32| (x - ox) * s, |y: f32| y * s);
        let (pc, sc) = (rgb(c.primary), rgb(c.secondary));
        let mut base = Dib::new(w, h)?;
        let mut own = vec![0u32; (w * h) as usize];
        {
            let px = base.px();
            // Glow over each metro, with noise so the dark gradient does not band
            for y in 0..h {
                for x in 0..w {
                    let mut g = 0.;
                    for (gx, gy, gw, k) in &plan.glow {
                        let (dx, dy) = ((x as f32 / s + ox - gx) / (gw * 0.75 + 60.), y as f32 / s - gy);
                        if dx.abs() < 3. {
                            g += k * 0.24 * (-dx * dx).exp() * if dy < 0. { (dy / 230.).exp() } else { (-dy / 60.).exp() };
                        }
                    }
                    if g > 0.002 {
                        let i = (y * w + x) as usize;
                        px[i] = col(pc, g + (unit(i as u32) - 0.5) * 0.012);
                    }
                }
            }
            let mut dot = |x: f32, y: f32, c: [f32; 3], k: f32| {
                let (x, y) = (x as i32, y as i32);
                if x >= 0 && x < w && y >= 0 && y < h {
                    let q = &mut px[(y * w + x) as usize];
                    let a = rgb(*q);
                    *q = col([a[0] + c[0] * k, a[1] + c[1] * k, a[2] + c[2] * k], 1.);
                }
            };
            for (x0, z0, x1, z1, gx) in &plan.streets {
                let (a, b) = ((gx + F * x0 / z0, ground(*z0)), (gx + F * x1 / z1, ground(*z1)));
                let n = ((b.0 - a.0).hypot(b.1 - a.1) * s).max(1.) as i32;
                (0..n).map(|i| i as f32 / n as f32).for_each(|t| dot(sx(a.0 + (b.0 - a.0) * t), sy(a.1 + (b.1 - a.1) * t), pc, 0.20));
            }
            // District borders
            for ([lx, lz, lw, ld], gx) in &plan.lots {
                let c = [(*lx, *lz), (lx + lw, *lz), (lx + lw, lz + ld), (*lx, lz + ld)].map(|(x, z)| (sx(gx + F * x / z), sy(ground(z))));
                for i in 0..4 {
                    let (a, b) = (c[i], c[(i + 1) % 4]);
                    let n = (b.0 - a.0).hypot(b.1 - a.1).max(1.) as i32;
                    (0..n).map(|k| k as f32 / n as f32).for_each(|t| dot(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, pc, 0.55));
                }
            }
        }
        // Buildings, far to near, so nearer ones cover what is behind them
        plan.faces.sort_by(|a, b| b.b[2].total_cmp(&a.b[2]));
        let mut wins: Vec<(Win, u32)> = vec![];
        for (n, f) in plan.faces.iter().enumerate() {
            raise(base.px(), &mut own, (w, h), s, ox, f, n as u32 * 2 + 2, if f.kind == Kind::Nation { pc } else { sc }, &mut wins);
        }
        // Streets and cables, visible only where nothing stands in front
        let mut routes = vec![];
        for (path, weight, sea) in &plan.routes {
            let mut pts = vec![];
            for p in path.windows(2) {
                let ((x0, z0), (x1, z1)) = (p[0], p[1]);
                let n = (((x1 - x0).powi(2) + (ground(z1) - ground(z0)).powi(2)).sqrt() / 3.).max(2.) as usize;
                for i in 0..n {
                    let t = i as f32 / n as f32;
                    let e = t * t * (3. - 2. * t);
                    let z = z0 + (z1 - z0) * t;
                    pts.push((sx(x0 + (x1 - x0) * e), sy(ground(z)), 10. / z));
                }
            }
            let px = base.px();
            for (x, y, k) in &pts {
                let r = (k * 1.1 * s).max(0.6);
                for dy in -(r.ceil() as i32)..=r.ceil() as i32 {
                    let (xi, yi) = (*x as i32, *y as i32 + dy);
                    for xi in xi..=xi + (3. * s) as i32 {
                        if xi >= 0 && xi < w && yi >= 0 && yi < h && own[(yi * w + xi) as usize] == 0 {
                            let q = &mut px[(yi * w + xi) as usize];
                            let a = (1. - (dy as f32 / (r + 0.5)).abs()).max(0.) * if *sea { 0.34 } else { 0.24 };
                            let (o, n) = (rgb(*q), sc.map(|v| v * a));
                            *q = col([o[0].max(n[0]), o[1].max(n[1]), o[2].max(n[2])], 1.);
                        }
                    }
                }
            }
            if pts.iter().any(|p| p.0 > -50. && p.0 < w as f32 + 50.) {
                routes.push(Route { pts, weight: *weight });
            }
        }
        // Names, largest first, where they fit
        plan.labels.sort_by(|a, b| b.4.total_cmp(&a.4));
        let (mut used, mut ops): (Vec<[f32; 4]>, Vec<Op>) = (vec![], vec![]);
        for (x, y, name, cap, c) in &plan.labels {
            let size = (15. + 2.6 * (c / 1000.).sqrt() * 2.).min(27.);
            let wide = ink.width(name, size, Font::Head) + 8. + ink.width(cap, size * 0.8, Font::Text);
            let r = [x - ox - wide / 2., y - 14. - size, wide, size + 6.];
            if r[0] < 10. || r[0] + wide > 2550. || used.iter().any(|u| r[0] < u[0] + u[2] + 8. && u[0] < r[0] + wide + 8. && r[1] < u[1] + u[3] && u[1] < r[1] + r[3]) {
                continue;
            }
            used.push(r);
            ops.push(Op::Text { s: name.clone(), x: r[0], y: y - 14., size, col: 0xE6F1F3F7, font: Font::Head, right: false });
            ops.push(Op::Text { s: cap.clone(), x: r[0] + wide, y: y - 14., size: size * 0.8, col: 0xB0A9AFBE, font: Font::Text, right: true });
        }
        ink.draw(&base, (0., 0.), s, &ops)?;

        let tw = (w + TILE - 1) / TILE;
        let mut tiles: Vec<Vec<Win>> = (0..tw * ((h + TILE - 1) / TILE)).map(|_| vec![]).collect();
        for (v, id) in wins {
            // Keep a window only if its own wall is still what you see there
            let seen = |x: i32, y: i32| x >= 0 && x < w && y >= 0 && y < h && own[(y * w + x) as usize] == id;
            let (x, y) = (v.x as i32, v.y as i32);
            if seen(x, y) && seen(x + v.w as i32 - 1, y + v.h as i32 - 1) && seen(x + v.w as i32 - 1, y) && seen(x, y + v.h as i32 - 1) {
                tiles[(y / TILE * tw + x / TILE) as usize].push(v);
            }
        }
        let mut solid = vec![0u64; own.len() / 64 + 1];
        own.iter().enumerate().filter(|o| *o.1 != 0).for_each(|(i, _)| solid[i / 64] |= 1 << (i % 64));
        let packet = (0..=MASK)
            .map(|i| {
                let d = [0usize, 390, 910, 1500].iter().map(|s| (i + MASK + 1 - s) & MASK).min().unwrap();
                (-(d as f32) / 60.).exp()
            })
            .collect();
        let mut city = City { w, h, base, strip: Dib::new(w, TILE)?, solid, wins: tiles, routes, cars: vec![], rain: vec![], packet, colors: c, t: 0., frame: 0, seed: side as u32 + 11, now: Flow::default() };
        for i in 0..city.wins.len() {
            city.light(i);
        }
        Ok(city)
    }

    /// Updates the windows of one tile. Returns whether anything changed.
    fn light(&mut self, tile: usize) -> bool {
        let (p, s, warn) = (rgb(self.colors.primary), rgb(self.colors.secondary), rgb(self.colors.warning));
        let (t, w) = (self.t, self.w);
        let f = &self.now;
        let px = self.base.px();
        let mut changed = false;
        for v in &self.wins[tile] {
            let c = match v.kind {
                Kind::Nation => {
                    // Each window keeps its own slow schedule, so the skyline is never still and never blinks.
                    let life = t * 0.045 + unit(v.seed) * 40.;
                    let (a, b) = (unit(v.seed ^ life as u32), unit(v.seed ^ (life as u32 + 1)));
                    let on = |r: f32| if r < 0.50 + 0.22 * f.disk { 0.30 + 0.70 * (r * 91.).fract() } else { 0.05 };
                    let k = (life.fract() * 6. - 5.).max(0.);
                    let lit = on(a) * (1. - k) + on(b) * k;
                    // One tide of light crosses every district together.
                    let tide = 0.80 + 0.20 * (v.x as f32 * 0.0035 + v.y as f32 * 0.002 - t * 0.42).sin();
                    // Disk activity climbs the towers on reads and descends on writes.
                    let way = if f.reads >= 0.5 { 1. } else { -1. };
                    let i = (v.block.wrapping_mul(977) as f32 % 2048. + t * (60. + 380. * f.disk) - way * v.up as f32 * 2.2) as i32 as usize & MASK;
                    let lift = self.packet[i] * (0.10 + 0.75 * f.disk);
                    let white = if v.seed % 8 == 0 { 0.55 } else { 0.08 };
                    col(mix(p, [1.; 3], white + 0.25 * lift), (lit * tide * v.tone * 1.12 + lift).min(1.))
                }
                Kind::Thread(i) => meter(v, f.threads.get(i as usize).copied().unwrap_or(0.), if f.hot[0] { warn } else { s }),
                Kind::Gpu(g) => meter(v, f.gpus.get(g as usize).copied().unwrap_or(0.), if f.hot[1 + g as usize & 3] { warn } else { s }),
            };
            for y in v.y as i32..v.y as i32 + v.h as i32 {
                let row = &mut px[(y * w + v.x as i32) as usize..][..v.w as usize];
                changed |= row[0] != c;
                row.fill(c);
            }
        }
        changed
    }

    /// The city as it stands, into the top-left of `d`.
    pub fn tint(&self, d: &mut Dib, r: Px) {
        self.base.blit(d.dc, 0, 0, r.w, r.h, r.x, r.y);
    }
    pub fn show(&self, dc: HDC) {
        self.base.blit(dc, 0, 0, self.w, self.h, 0, 0);
    }

    /// Advances by `dt` seconds. `amount` scales traffic and rain. Only tiles that changed are drawn.
    pub fn animate(&mut self, dc: HDC, f: &Flow, dt: f32, amount: f32, skip: &[Px]) {
        let k = (dt * 1.2).min(1.);
        let ease = |a: &mut f32, b: f32| *a += (b - *a) * k;
        let n = &mut self.now;
        for (a, b) in [(&mut n.net, f.net), (&mut n.net_in, f.net_in), (&mut n.disk, f.disk), (&mut n.reads, f.reads), (&mut n.page, f.page)] {
            ease(a, b);
        }
        (n.hot, n.gpus) = (f.hot, f.gpus.clone());
        n.threads.resize(f.threads.len(), 0.);
        n.threads.iter_mut().zip(&f.threads).for_each(|(a, b)| *a += (b - *a) * (dt * 3.).min(1.));
        self.t += dt;
        self.frame += 1;
        let (net, net_in, page) = (n.net, n.net_in, n.page);
        let (w, h, s) = (self.w, self.h, self.h as f32 / 1440.);
        let tw = (w + TILE - 1) / TILE;
        let mut dirty = vec![false; self.wins.len()];

        // Every tile gets its turn within about two seconds, in scattered order. This machine is live.
        let home = |v: &Vec<Win>| v.first().is_some_and(|v| v.kind != Kind::Nation);
        for i in 0..self.wins.len() {
            let turn = (hash(i as u32) as usize % 28) == self.frame % 28 || (self.frame % 4 == 0 && home(&self.wins[i]));
            if turn && !self.wins[i].is_empty() {
                dirty[i] = self.light(i);
            }
        }
        let mark = |x: i32, y: i32, dirty: &mut Vec<bool>| {
            for (dx, dy) in [(-6, -6), (6, -6), (-6, 6), (6, 6)] {
                let (x, y) = (x + dx, y + dy);
                if x >= 0 && x < w && y >= 0 && y < h {
                    dirty[(y / TILE * tw + x / TILE) as usize] = true;
                }
            }
        };
        // Traffic: how much, and which way, is the network right now
        let want = (amount * (26. + 210. * net * net)) as usize;
        let total: f32 = self.routes.iter().map(|r| r.weight).sum();
        if self.cars.len() < want && total > 0. {
            for _ in 0..3 {
                let mut pick = rnd(&mut self.seed) * total;
                let route = self.routes.iter().position(|r| { pick -= r.weight; pick <= 0. }).unwrap_or(0);
                let inbound = rnd(&mut self.seed) < net_in;
                let at = rnd(&mut self.seed) * self.routes[route].pts.len() as f32;
                self.cars.push(Car { route, at, speed: 34. + 60. * rnd(&mut self.seed), inbound, was: (-99, -99) });
            }
        } else if self.cars.len() > want + 6 {
            let c = self.cars.swap_remove(self.frame % self.cars.len());
            mark(c.was.0, c.was.1, &mut dirty);
        }
        for c in &mut self.cars {
            let pts = &self.routes[c.route].pts;
            mark(c.was.0, c.was.1, &mut dirty);
            let here = pts[(c.at as usize).min(pts.len() - 1)];
            c.at += c.speed * (0.7 + 0.9 * net) * here.2 * dt * if c.inbound { -1. } else { 1. };
            c.at = c.at.rem_euclid(pts.len() as f32);
            let p = pts[c.at as usize % pts.len()];
            c.was = (p.0 as i32, p.1 as i32);
            mark(c.was.0, c.was.1, &mut dirty);
        }
        let drops = (amount * 70. * page * page) as usize;
        while self.rain.len() < drops {
            let (x, y, v) = (rnd(&mut self.seed) * w as f32, rnd(&mut self.seed) * h as f32, 500. + 500. * rnd(&mut self.seed));
            self.rain.push(Drop_ { x, y, v: v * s });
        }
        self.rain.iter().for_each(|d| (0..2).for_each(|i| mark(d.x as i32, d.y as i32 + i * 14, &mut dirty)));
        self.rain.truncate(drops);
        for d in &mut self.rain {
            d.y += d.v * dt;
            d.x -= d.v * dt * 0.07;
            if d.y > h as f32 {
                (d.x, d.y) = (rnd(&mut self.seed) * w as f32, -20.);
            }
            (0..2).for_each(|i| mark(d.x as i32, d.y as i32 + i * 14, &mut dirty));
        }

        let sc = rgb(self.colors.secondary);
        let mut strip = std::mem::replace(&mut self.strip, Dib::new(1, 1).expect("small bitmap"));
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
                let px = strip.px();
                let mut add = |x: i32, y: i32, c: [f32; 3], a: f32| {
                    if x >= x0 && x < x1 && y >= y0 && y < y0 + bh {
                        let q = &mut px[((y - y0) * w + x) as usize];
                        let ch = |sh: u32, v: f32| ((*q >> sh & 255) + (v * a * 255.) as u32).min(255) << sh;
                        *q = ch(16, c[0]) | ch(8, c[1]) | ch(0, c[2]);
                    }
                };
                for c in &self.cars {
                    if c.was.1 < y0 - 6 || c.was.1 > y0 + bh + 6 {
                        continue;
                    }
                    let pts = &self.routes[c.route].pts;
                    for back in 0..5 {
                        let i = c.at as i32 + back * if c.inbound { 1 } else { -1 };
                        let Some(p) = usize::try_from(i).ok().and_then(|i| pts.get(i)) else { continue };
                        let (x, y) = (p.0 as i32, p.1 as i32);
                        if x < 0 || x >= w || y < 0 || y >= h || self.solid[(y * w + x) as usize / 64] >> ((y * w + x) % 64) & 1 == 1 {
                            continue;
                        }
                        let a = (0.85 - back as f32 * 0.17) * p.2.min(1.).max(0.45);
                        let hot = mix(sc, [1.; 3], if back == 0 { 0.6 } else { 0.1 });
                        (0..3).for_each(|dx| add(x + dx, y, hot, a));
                        if p.2 > 0.75 {
                            (0..3).for_each(|dx| add(x + dx, y + 1, hot, a * 0.6));
                        }
                    }
                }
                for d in &self.rain {
                    for i in 0..(13. * s) as i32 {
                        add((d.x - i as f32 * -0.07) as i32, d.y as i32 - i, mix(sc, [1.; 3], 0.5), 0.17 * (1. - i as f32 / 14.));
                    }
                }
                strip.blit(dc, x0, y0, x1 - x0, bh, x0, 0);
            }
        }
        self.strip = strip;
    }
}

fn meter(v: &Win, load: f32, c: [f32; 3]) -> u32 {
    let edge = (load * 255. - v.up as f32) / 24. + 0.5;
    col(mix(c, [1.; 3], 0.12), 0.10 + 0.88 * edge.clamp(0., 1.))
}

/// Draws one box and collects its windows.
#[allow(clippy::too_many_arguments)]
fn raise(px: &mut [u32], own: &mut [u32], (w, h): (i32, i32), s: f32, ox: f32, f: &Face, id: u32, c: [f32; 3], wins: &mut Vec<(Win, u32)>) {
    let [x0, x1, z0, d, tall, gx] = f.b;
    let z1 = z0 + d;
    let (ax, bx) = ((gx + F * x0 / z0 - ox) * s, (gx + F * x1 / z0 - ox) * s);
    let (fx0, fx1) = ((gx + F * x0 / z1 - ox) * s, (gx + F * x1 / z1 - ox) * s);
    if ax.min(fx0) > w as f32 || bx.max(fx1) < 0. {
        return;
    }
    let y = |z: f32, up: f32| (ground(z) - F * up / z) * s;
    let ours = f.kind != Kind::Nation;
    let haze = if ours { 1.6 } else { (1.5 - z0 / 40.).max(0.5) };
    let mut fill = |x: i32, top: f32, bot: f32, k: f32, edge: f32, id: u32| {
        if x < 0 || x >= w {
            return;
        }
        let (t, b) = ((top as i32).clamp(0, h), (bot as i32).clamp(0, h));
        for yy in t..b {
            let i = (yy * w + x) as usize;
            // Walls fade into the ground, so towers rise out of the dark.
            let rise = (b - yy) as f32 / (b - t).max(1) as f32;
            px[i] = col(c, k * (0.35 + 0.65 * rise) + if yy == t { edge } else { 0. });
            own[i] = id;
        }
    };
    // Roof, seen when the box is below the camera
    if y(z1, tall) < y(z0, tall) {
        let (ty, by) = (y(z1, tall), y(z0, tall));
        for x in ax.min(fx0) as i32..bx.max(fx1) as i32 {
            let xf = x as f32;
            // Where this column crosses the slanted left and right edges
            let at = |a: f32, b: f32| if (b - a).abs() < 0.01 { 0. } else { ((xf - a) / (b - a)).clamp(0., 1.) };
            let (lo, hi) = (if xf < ax { at(ax, fx0) } else { 0. }, if xf > fx1 && fx1 < bx { at(bx, fx1) } else { 1. });
            let lo = if xf > bx { at(bx, fx1).max(lo) } else { lo };
            let hi = if xf < fx0 { at(ax, fx0).min(hi) } else { hi };
            if hi > lo {
                fill(x, by + (ty - by) * hi, by + (ty - by) * lo, 0.075 * haze, 0.10 * haze, id + 1);
            }
        }
    }
    // The side facing the middle of the view
    let (near, far) = if x0 > 0. { (ax, fx0) } else { (bx, fx1) };
    if (x0 > 0. || x1 < 0.) && (near - far).abs() > 0.7 {
        for x in near.min(far) as i32..near.max(far) as i32 {
            let t = ((x as f32 - near) / (far - near)).clamp(0., 1.);
            // Depth is linear in 1/z along the edge
            let z = 1. / (1. / z0 + (1. / z1 - 1. / z0) * t);
            fill(x, y(z, tall), y(z, 0.), 0.035 * haze, 0.08 * haze, id + 1);
        }
    }
    for x in ax as i32..bx as i32 {
        let rim = if x == ax as i32 { 0.11 } else { 0. };
        fill(x, y(z0, tall), y(z0, 0.), (0.05 + rim) * haze, 0.22 * haze, id);
    }
    // Windows
    let unit_px = F / z0 * s;
    let (px_w, px_h) = if ours { (bx - ax, (0.05 * unit_px).max(4.)) } else { ((0.030 * unit_px).max(3.), (0.036 * unit_px).max(3.)) };
    let (cols, rows) = (((bx - ax - 1.) / px_w).round().max(1.) as i32, ((y(z0, 0.) - y(z0, tall) - 2.) / px_h) as i32);
    let step = (bx - ax) / cols as f32;
    for i in 0..cols {
        for j in 0..rows {
            let ww = if ours { step - 3. } else { step * 0.55 }.max(1.);
            let (wx, wy) = (ax + step * i as f32 + (step - ww) / 2., y(z0, tall) + 2. + px_h * j as f32);
            let seed = f.seed.wrapping_mul(131).wrapping_add((i * 4099 + j * 257) as u32);
            if wx < 0. || wx > w as f32 || wy < 0. || (!ours && hash(seed) % 11 == 0) {
                continue;
            }
            wins.push((Win { x: wx as i16, y: wy as i16, w: (ww as u8).max(1), h: ((px_h * 0.55) as u8).max(1), up: (255 - 255 * j / rows.max(1)) as u8, kind: f.kind, tone: f.tone * haze.min(1.), seed: hash(seed), block: f.seed }, id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn district_area_follows_market_cap() {
        let v = [5., 3.5, 3.4, 2.1, 1.9, 0.3];
        let mut r = vec![];
        treemap(&v, [0., 0., 6., 3.], &mut r);
        let total: f32 = v.iter().sum();
        for (a, b) in v.iter().zip(&r) {
            assert!((b[2] * b[3] / 18. - a / total).abs() < 1e-4);
        }
    }
}
