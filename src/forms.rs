//! Architecture for each power: shapes that carry a house style, drawn from their buildings, products and colors.
//! No names, logos or lettering. Shapes are signed distance fields, rendered once into a small light map.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Form {
    Ring,
    Arches,
    Panes,
    Blades,
    Spheres,
    Gantry,
    Sunburst,
    Wave,
    Loops,
    Wafer,
    Tee,
    Twist,
    Trident,
    Stack,
    Notch,
    Leaves,
    Bars,
    Lenses,
    Orb,
    Bridges,
    Drums,
    Dies,
    Stripes,
    Cradle,
    Lattice,
    Beams,
    Steps,
}

type P = [f32; 3];
const GRID: u8 = 4;
const BAND: u8 = 8;
const GLOW: u8 = 16;

fn len2(a: f32, b: f32) -> f32 {
    a.hypot(b)
}
fn bx(p: P, c: P, h: P) -> f32 {
    let q = [0, 1, 2].map(|i| (p[i] - c[i]).abs() - h[i]);
    let o = q.map(|v| v.max(0.));
    (o[0] * o[0] + o[1] * o[1] + o[2] * o[2]).sqrt() + q[0].max(q[1]).max(q[2]).min(0.)
}
/// Upright cylinder
fn cy(p: P, c: P, r: f32, h: f32) -> f32 {
    let (a, b) = (len2(p[0] - c[0], p[2] - c[2]) - r, (p[1] - c[1]).abs() - h);
    a.max(b).min(0.) + len2(a.max(0.), b.max(0.))
}
/// Disc facing the viewer
fn disc(p: P, c: P, r: f32, h: f32) -> f32 {
    cy([p[0], p[2], p[1]], [c[0], c[2], c[1]], r, h)
}
/// Ring facing the viewer
fn hoop(p: P, c: P, r: f32, t: f32) -> f32 {
    len2(len2(p[0] - c[0], p[1] - c[1]) - r, p[2] - c[2]) - t
}
/// Flat ring with a square section
fn halo(p: P, c: P, r: f32, w: f32, h: f32) -> f32 {
    let (a, b) = ((len2(p[0] - c[0], p[2] - c[2]) - r).abs() - w, (p[1] - c[1]).abs() - h);
    a.max(b).min(0.) + len2(a.max(0.), b.max(0.))
}
fn ball(p: P, c: P, r: f32) -> f32 {
    ((p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2) + (p[2] - c[2]).powi(2)).sqrt() - r
}
/// `p` turned about the axis through `c`, in the picture plane or about the vertical
fn lean(p: P, c: P, a: f32) -> P {
    let (s, k) = a.sin_cos();
    let (x, y) = (p[0] - c[0], p[1] - c[1]);
    [c[0] + x * k + y * s, c[1] - x * s + y * k, p[2]]
}
fn turn(p: P, a: f32) -> P {
    let (s, k) = a.sin_cos();
    [p[0] * k + p[2] * s, p[1], -p[0] * s + p[2] * k]
}

/// Distance and material: low two bits pick a color, the rest say how the surface is lit.
fn shape(f: Form, p: P) -> (f32, u8) {
    let mut best = (9f32, 0u8);
    let mut add = |d: f32, m: u8| {
        if d < best.0 {
            best = (d, m);
        }
    };
    match f {
        Form::Ring => {
            add(halo(p, [0., 0.13, 0.], 0.66, 0.09, 0.10), BAND);
            add(bx(p, [0., 0.86, 0.], [0.15, 0.84, 0.03]) - 0.025, 0);
            add(halo(p, [0., 0.27, 0.], 0.66, 0.075, 0.006), GLOW);
        }
        Form::Arches => {
            for (i, r) in [0.74f32, 0.56, 0.38, 0.20].into_iter().enumerate() {
                add(hoop(p, [0., 0.02, 0.05 * i as f32], r * 1.25, 0.055), i as u8 | BAND);
            }
            add(bx(p, [0.62, 0.6, 0.35], [0.09, 0.6, 0.09]), GRID | 1);
            add(bx(p, [-0.5, 0.42, 0.4], [0.12, 0.42, 0.1]), GRID);
        }
        Form::Panes => {
            for (i, (x, y)) in [(-0.27, 0.98), (0.27, 0.98), (-0.27, 0.40), (0.27, 0.40)].into_iter().enumerate() {
                add(bx(p, [x, y, 0.], [0.245, 0.265, 0.17]), i as u8 | GRID);
            }
            add(bx(p, [0., 0.05, 0.], [0.75, 0.05, 0.34]), BAND | 2);
        }
        Form::Blades => {
            for i in 0..6 {
                let k = i as f32;
                let c = [-0.62 + 0.23 * k, 0., 0.10 * (k % 2.)];
                let q = lean(p, c, 0.30 - 0.03 * k);
                let h = 0.24 + 0.125 * k;
                // Cut on the bias, so every blade ends in an edge
                add(bx(q, [c[0], h, c[2]], [0.075, h, 0.20]).max((q[0] - c[0]) * 1.2 + q[1] - 1.9 * h), if i % 2 == 0 { GRID } else { 0 });
            }
        }
        Form::Spheres => {
            add(bx(p, [-0.30, 0.80, 0.1], [0.17, 0.80, 0.15]), GRID);
            add(bx(p, [0.28, 0.52, 0.3], [0.15, 0.52, 0.13]), GRID);
            for (x, z, r) in [(0.02, -0.35, 0.22), (0.40, -0.30, 0.17), (-0.32, -0.32, 0.15)] {
                add(ball(p, [x, r * 0.85, z], r), GRID | 1);
            }
            add(hoop(p, [-0.05, 0.92, -0.12], 0.46, 0.010).max(p[1] - 0.68), GLOW | 1);
        }
        Form::Gantry => {
            let r = 0.115 * (1. - ((p[1] - 1.15) / 0.42).clamp(0., 1.).powi(2)).max(0.02).sqrt();
            add(cy(p, [-0.10, 0.80, 0.], r, 0.76) * 0.8, 0);
            add(bx(p, [0.28, 0.86, 0.], [0.075, 0.86, 0.075]), GRID | 1);
            for y in [0.62, 1.12] {
                add(bx(p, [0.08, y, 0.], [0.2, 0.014, 0.12]), 1);
            }
            for x in [-0.22, 0.02] {
                add(bx(lean(p, [x, 0.12, 0.], (x + 0.1) * 2.), [x, 0.12, 0.], [0.02, 0.14, 0.1]), 0);
            }
            add(bx(p, [0., 0.02, 0.], [0.7, 0.02, 0.4]), BAND | 1);
        }
        Form::Sunburst => {
            let c = [0., 1.02, 0.];
            let (x, y) = (p[0], p[1] - c[1]);
            let step = std::f32::consts::TAU / 11.;
            let a = y.atan2(x);
            let id = (a / step).round();
            let (s, k) = (a - id * step).sin_cos();
            let r = len2(x, y);
            let reach = 0.40 + 0.09 * (id * 2.4).sin();
            add(bx([r * k, r * s, p[2]], [reach * 0.55, 0., 0.], [reach * 0.45, 0.030 + 0.03 * r, 0.05]) * 0.8, 0);
            for (i, w) in [0.46, 0.33, 0.21, 0.11].into_iter().enumerate() {
                add(bx(p, [0., 0.09 + 0.15 * i as f32, 0.], [w, 0.075, w * 0.8]) - 0.012, BAND | 1);
            }
        }
        Form::Wave => {
            for i in 0..11 {
                let k = i as f32;
                let h = 0.40 + 0.26 * (k * 0.95 + 0.5).sin() + 0.02 * k;
                add(bx(p, [-0.65 + 0.13 * k, h, 0.05 * (k * 0.95).cos()], [0.048, h, 0.18]), if i % 3 == 1 { 0 } else { GRID });
            }
        }
        Form::Loops => {
            for s in [-1f32, 1.] {
                let q = turn([p[0] - 0.33 * s, p[1], p[2]], 0.55 * s);
                add(hoop(q, [0., 0.60, 0.], 0.36, 0.075), BAND);
            }
            add(bx(p, [0., 0.07, 0.1], [0.88, 0.065, 0.34]), BAND | 1);
        }
        Form::Wafer => {
            add(bx(p, [0., 0.16, 0.1], [0.85, 0.16, 0.36]), BAND | 1);
            add(bx(p, [-0.6, 0.36, 0.2], [0.18, 0.08, 0.2]), BAND | 1);
            add(disc(p, [0.1, 0.92, 0.], 0.56, 0.02), GRID);
            add(hoop(p, [0.1, 0.92, 0.], 0.585, 0.014), GLOW);
        }
        Form::Tee => {
            add(bx(p, [0., 0.10, 0.15], [0.95, 0.10, 0.34]), BAND | 1);
            let w = 0.10 * (0.5 + p[1] * 0.55).clamp(0.3, 1.);
            add(bx(p, [0., 0.70, 0.], [w, 0.56, 0.08]) * 0.9, 0);
            add(hoop(p, [0., 0.10, 0.], 1.16, 0.05).max(p[0].abs() - 0.42).max(0.5 - p[1]), 0);
        }
        Form::Twist => {
            let q = turn(p, p[1] * 0.75);
            for k in 0..6 {
                let q = turn(q, k as f32 * std::f32::consts::FRAC_PI_3);
                add(bx(q, [0.27, 0.80, 0.08], [0.028, 0.80, 0.15]) * 0.8, BAND);
            }
        }
        Form::Trident => {
            for (x, h, z) in [(-0.40f32, 0.52, 0.), (0., 0.80, 0.12), (0.40, 0.62, 0.)] {
                let t = 0.15 * (1.06 - 0.3 * p[1] / (2. * h));
                add(bx(p, [x, h, z], [t, h, t]) * 0.9, GRID);
            }
            add(halo(lean(p, [0., 0.86, 0.], -0.24), [0., 0.86, 0.], 0.66, 0.02, 0.012), GLOW);
        }
        Form::Stack => {
            for i in 0..9 {
                add(bx(p, [0., 0.09 + 0.135 * i as f32, 0.], [0.40, 0.040, 0.28]), if i % 4 == 0 { 0 } else { BAND });
            }
            for (x, z) in [(-0.32, -0.2), (0.32, -0.2), (0.32, 0.2)] {
                add(cy(p, [x, 0.6, z], 0.022, 0.6), GLOW | 1);
            }
        }
        Form::Notch => {
            let o = bx(p, [0.05, 0.62, 0.], [0.52, 0.52, 0.13]);
            add(o.max(-bx(p, [-0.17, 0.40, 0.], [0.38, 0.38, 0.5])), GRID);
            add(bx(p, [-0.30, 0.27, 0.], [0.17, 0.17, 0.13]), GRID | 1);
        }
        Form::Leaves => {
            for (s, m) in [(-1f32, 0u8), (1., 1)] {
                let q = lean(p, [0.12 * s, 0., 0.], 0.22 * s);
                let w = 0.17 * (1. - (q[1] / 1.5 - 0.42).powi(2) * 3.).max(0.1);
                add(bx(q, [0.14 * s, 0.72, 0.08 * s], [w, 0.72, 0.07]) * 0.8, m | BAND);
            }
        }
        Form::Bars => {
            for (i, h) in [0.30, 0.52, 0.86, 0.52, 0.30, 0.52, 0.86, 0.52, 0.30].into_iter().enumerate() {
                add(cy(p, [-0.64 + 0.16 * i as f32, h * 0.75, 0.], 0.034, h * 0.75), BAND);
            }
            add(bx(p, [0., 0.20, 0.], [0.78, 0.018, 0.12]), 0);
        }
        Form::Lenses => {
            for i in 0..6 {
                let k = i as f32;
                let x = -0.62 + 0.25 * k;
                let r = 0.40 - 0.045 * k;
                add(len2(len2(p[1] - 0.62, p[2]) - r, p[0] - x) - 0.035, if i % 2 == 0 { 0 } else { BAND });
            }
            add(len2(p[1] - 0.62, p[2]).max(p[0].abs() - 0.95) - 0.012, GLOW | 1);
            add(bx(p, [0., 0.08, 0.], [0.8, 0.08, 0.3]), BAND);
        }
        Form::Orb => {
            add(ball(p, [0., 1.02, 0.], 0.24), 0);
            add(hoop(p, [0., 1.02, 0.], 0.36, 0.018), GLOW);
            for s in [-1f32, 1.] {
                add(bx(lean(p, [0., 0.10, 0.], -0.75 * s), [0., 0.52, 0.], [0.05, 0.46, 0.12]).max(-p[1]), BAND);
            }
        }
        Form::Bridges => {
            add(bx(p, [-0.27, 0.60, 0.], [0.16, 0.60, 0.15]), GRID);
            add(bx(p, [0.27, 0.80, 0.08], [0.16, 0.80, 0.15]), GRID);
            for (y, a) in [(0.28, 0.), (0.62, 0.16), (1.02, -0.12)] {
                add(bx(lean(p, [0., y, 0.], a), [0., y, 0.], [0.34, 0.055, 0.10]), BAND | 1);
            }
        }
        Form::Drums => {
            for (x, z, h) in [(-0.46, 0., 0.42), (0., 0.22, 0.60), (0.46, 0., 0.50)] {
                add(cy(p, [x, h, z], 0.205, h), BAND);
                add(halo(p, [x, 2. * h, z], 0.20, 0.012, 0.012), GLOW);
            }
        }
        Form::Dies => {
            for (i, w) in [0.52, 0.40, 0.28].into_iter().enumerate() {
                let y = 0.17 + 0.32 * i as f32;
                add(bx(p, [0., y, 0.], [w, 0.14, w * 0.7]).max(-bx(p, [w, y, -w * 0.7], [0.12, 0.3, 0.12])), if i == 1 { BAND } else { GRID });
            }
        }
        Form::Stripes => {
            for i in 0..8 {
                let w = if (2..6).contains(&i) { 0.17 } else { 0.46 };
                add(bx(p, [0., 0.09 + 0.20 * i as f32, 0.], [w, 0.062, 0.17]), BAND);
            }
            add(bx(p, [0., 0.76, 0.02], [0.12, 0.76, 0.10]), 0);
        }
        Form::Cradle => {
            add(hoop(p, [0., 0.80, 0.], 0.56, 0.11).max(p[1] - 0.86), BAND);
            for s in [-1f32, 1.] {
                add(ball(p, [0.56 * s, 0.92, 0.], 0.13), GLOW);
            }
            add(bx(p, [0., 0.12, 0.], [0.3, 0.12, 0.2]), GRID);
        }
        Form::Lattice => {
            for i in 0..4 {
                let y = 0.18 + 0.32 * i as f32;
                for s in [-1f32, 1.] {
                    add(bx(lean(p, [0., y, 0.], 0.62 * s), [0., y, 0.], [0.30, 0.020, 0.07]), 0);
                }
            }
            for x in [-0.25, 0.25] {
                add(bx(p, [x, 0.66, 0.], [0.028, 0.66, 0.07]), BAND);
            }
        }
        Form::Beams => {
            for y in [0.52, 0.98] {
                add(bx(p, [0., y, 0.], [0.58, 0.085, 0.13]), BAND);
            }
            for x in [-0.42, 0.42] {
                add(bx(p, [x, 0.5, 0.05], [0.03, 0.5, 0.04]), 0);
            }
        }
        Form::Steps => {
            for (i, n) in [5, 4, 3, 4, 5].into_iter().enumerate() {
                for j in 0..n {
                    add(bx(p, [-0.44 + 0.22 * i as f32, 0.11 + 0.22 * j as f32, 0.], [0.095, 0.095, 0.10]), (j.min(3)) as u8 | GRID);
                }
            }
        }
    }
    best
}

fn hash(x: i32, y: i32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E3779B1) ^ (y as u32).wrapping_mul(0x85EBCA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B3C6D);
    h ^ h >> 13
}

#[derive(Clone, Copy, Default)]
pub struct Texel {
    /// how much of the pixel is building
    pub cover: f32,
    /// structural light for each of the four colors
    pub light: [f32; 4],
    /// office window light, and when in the working day it comes on (0 to 255)
    pub window: f32,
    pub when: u8,
}
pub struct Sprite {
    pub w: usize,
    /// pixels from the left edge to the center, and from the top to the ground
    pub cx: usize,
    pub ground: usize,
    pub px: Vec<Texel>,
}

/// Renders a form at `s` pixels per unit, seen from slightly above and turned by `yaw`.
pub fn render(f: Form, s: f32, yaw: f32) -> Sprite {
    const SS: usize = 2;
    let (w, h) = ((2.5 * s) as usize, (2.05 * s) as usize);
    let (cx, ground) = (w / 2, (1.86 * s) as usize);
    let (ww, hh) = (w * SS, h * SS);
    let (es, ec) = 0.17f32.sin_cos();
    let (ys, yc) = yaw.sin_cos();
    // From picture space (right, up, into the picture) to the world
    let world = |u: f32, v: f32, z: f32| {
        let (y, d) = (v * ec - z * es, v * es + z * ec);
        [u * yc + d * ys, y, -u * ys + d * yc]
    };
    // depth, normal, material, hit
    let mut hits = vec![(9f32, [0f32; 3], 0u8, [0f32; 3]); ww * hh];
    for (i, o) in hits.iter_mut().enumerate() {
        let (x, y) = (i % ww, i / ww);
        let (u, v) = ((x as f32 + 0.5) / SS as f32 / s - cx as f32 / s, (ground as f32 - (y as f32 + 0.5) / SS as f32) / s);
        let mut t = -1.6f32;
        for _ in 0..70 {
            let p = world(u, v, t);
            if p[1] < -0.002 || t > 1.6 {
                break;
            }
            let (d, m) = shape(f, p);
            if d < 0.0025 {
                let e = 0.004;
                let g = [[e, 0., 0.], [0., e, 0.], [0., 0., e]].map(|a| shape(f, [p[0] + a[0], p[1] + a[1], p[2] + a[2]]).0 - d);
                let l = (g[0] * g[0] + g[1] * g[1] + g[2] * g[2]).sqrt().max(1e-6);
                *o = (t, g.map(|v| v / l), m, p);
                break;
            }
            t += d.max(0.002) * 0.9;
        }
    }
    let eye = world(0., 0., -1.);
    let mut px = vec![Texel::default(); w * h];
    for y in 0..hh - 1 {
        for x in 0..ww - 1 {
            let (t, n, m, p) = hits[y * ww + x];
            if t > 5. {
                continue;
            }
            let o = &mut px[y / SS * w + x / SS];
            let part = 1. / (SS * SS) as f32;
            o.cover += part;
            let (r, b) = (&hits[y * ww + x + 1], &hits[(y + 1) * ww + x]);
            let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            let edge = [r, b].iter().any(|q| (q.0 - t).abs() > 0.05 || dot(q.1, n) < 0.85);
            let facing = dot(n, eye).abs().min(1.);
            let key = (n[0] * -0.45 + n[1] * 0.75 + n[2] * -0.48).max(0.);
            // Structures stand in dark water: light gathers toward the top.
            let rise = 0.10 + 0.90 * (p[1] / 0.95).clamp(0., 1.);
            // Walls are woven from upright strands, each lit along one stretch of its length.
            let a = if n[0].abs() > n[2].abs() { p[2] } else { p[0] };
            let strand = |w: f32, seed: i32| {
                let id = (a / w).floor() as i32;
                let r = |k: i32| (hash(id, seed + k) & 1023) as f32 / 1023.;
                let (mid, half) = (r(1) * 1.5, 0.12 + 0.5 * r(2));
                r(3).powi(3) * (1. - ((p[1] - mid) / half).powi(2)).max(0.)
            };
            let woven = if n[1].abs() < 0.7 { 0.55 * strand(0.016, 3) + 0.30 * strand(0.05, 40) } else { 0.10 };
            let k = if m & GLOW != 0 {
                1.
            } else {
                (0.03 + 0.09 * key + 0.40 * (1. - facing).powi(3) + woven) * rise + if edge { 0.75 * rise } else { 0. }
            };
            o.light[m as usize & 3] += k * part;
            if m & (GRID | BAND) != 0 && n[1].abs() < 0.6 && !edge {
                let (cw, ch) = if m & GRID != 0 { (0.042, 0.050) } else { (0.17, 0.052) };
                let (gx, gy) = (a / cw, p[1] / ch);
                let (fx, fy) = (gx - gx.floor(), gy - gy.floor());
                if (0.22..0.80).contains(&fy) && (m & BAND != 0 || (0.20..0.80).contains(&fx)) {
                    o.window += part;
                    // Floors tend to keep the same hours; rooms differ a little.
                    let floor = hash(gy.floor() as i32, 7) & 255;
                    let room = hash(gx.floor() as i32 + 91, gy.floor() as i32) & 255;
                    o.when = ((floor * 2 + room * 3) / 5) as u8;
                }
            }
        }
    }
    Sprite { w, cx, ground, px }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_form_is_visible_grounded_and_distinct() {
        use Form::*;
        let all = [Ring, Arches, Panes, Blades, Spheres, Gantry, Sunburst, Wave, Loops, Wafer, Tee, Twist, Trident, Stack, Notch, Leaves, Bars, Lenses, Orb, Bridges, Drums, Dies, Stripes, Cradle, Lattice, Beams, Steps];
        let mut seen: Vec<Vec<bool>> = vec![];
        for f in all {
            let s = render(f, 40., 0.3);
            let mask: Vec<bool> = s.px.iter().map(|t| t.cover > 0.5).collect();
            let area = mask.iter().filter(|m| **m).count();
            assert!(area > 250, "{f:?} covers {area}");
            assert!((0..s.w).any(|x| mask[(s.ground - 6) * s.w + x]), "{f:?} floats");
            assert!((0..s.w).all(|x| !mask[x]), "{f:?} is cut off at the top");
            for o in &seen {
                assert!(o.iter().zip(&mask).filter(|(a, b)| a != b).count() * 5 > area, "{f:?} looks like another form");
            }
            seen.push(mask);
        }
    }
}
