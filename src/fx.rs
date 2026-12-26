//! The wall. Art is stored as two light channels and colored on demand, so a color change needs no reload.
//!
//! Readings move the art's own light instead of drawing over it: network runs along the beam, disk runs along
//! the filaments, paging ripples the floor, and heat sets how bright the wall is and how it breathes.
use crate::gfx::*;
use windows::Win32::Graphics::Gdi::HDC;

const BAND: i32 = 64;
const MASK: usize = 2047;
/// Where the reflective floor begins, as a share of the height
const FLOOR: f32 = 0.665;

/// Each value is 0 to 1 against the last 24 hours, except the shares.
#[derive(Clone, Copy, Default)]
pub struct Flow {
    pub net: f32,
    /// share of network traffic coming in
    pub net_in: f32,
    pub disk: f32,
    /// share of disk traffic that is reads
    pub reads: f32,
    pub page: f32,
    pub heat: f32,
}

struct Ember {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    life: f32,
    size: f32,
}

pub struct Wall {
    w: i32,
    h: i32,
    /// red light, blue light
    map: Vec<[u8; 2]>,
    /// lit 64-pixel tiles, the only ones that move
    lit: Vec<bool>,
    /// bright spots embers can rise from
    edges: Vec<(i32, i32)>,
    heat: (f32, f32),
    primary: [f32; 3],
    warning: [f32; 3],
    second: [u32; 3],
    danger: bool,
    /// per column: primary color, and heat gain where 256 is unchanged
    hue: Vec<[u32; 3]>,
    gain: Vec<i32>,
    // Tables indexed by position plus phase
    swell: Vec<i32>,
    packet: Vec<i32>,
    offset: Vec<u32>,
    now: Flow,
    phase: [f32; 4],
    embers: Vec<Ember>,
    seed: u32,
    strip: Dib,
}

/// The motion of one frame. `STILL` is the resting picture.
#[derive(Clone, Copy)]
struct Motion {
    breath: i32,
    a: u32,
    b: u32,
    fall: u32,
    down: bool,
    disk: i32,
    run: u32,
    net: i32,
    ripple: f32,
    wave: f32,
}
const STILL: Motion = Motion { breath: 0, a: 0, b: 0, fall: 0, down: true, disk: 0, run: 0, net: 0, ripple: 0., wave: 0. };

impl Wall {
    pub fn new(mut art: Dib, side: usize) -> Result<Wall, windows::core::Error> {
        let (w, h) = (art.w, art.h);
        // The slabs are dark grey in the art. Taking out the grey keeps them black in every color.
        let map: Vec<[u8; 2]> = art
            .px()
            .iter()
            .map(|p| {
                let (r, g, b) = (p >> 16 & 255, p >> 8 & 255, p & 255);
                let grey = r.min(g).min(b).min(48);
                // Near-black dust is invisible but would cost as much to animate as the wall.
                let clean = |v: u32| if v < 7 { 0 } else { v as u8 };
                [clean(r - grey), clean(b - grey)]
            })
            .collect();
        let (tw, th) = ((w + BAND - 1) / BAND, (h + BAND - 1) / BAND);
        let mut bright = vec![0u32; (tw * th) as usize];
        let mut edges = vec![];
        for (i, [r, b]) in map.iter().enumerate() {
            let (x, y) = (i as i32 % w, i as i32 / w);
            if (*r).max(*b) > 80 {
                bright[(y / BAND * tw + x / BAND) as usize] += 1;
            }
            if *r > 210 && i % 97 == 0 && y < (h as f32 * FLOOR) as i32 {
                edges.push((x, y));
            }
        }
        let mut seed = 0x9E3779B9u32.wrapping_mul(side as u32 + 3);
        let packet = (0..=MASK)
            .map(|i| {
                // A sharp head and a fading tail, at uneven spacing.
                let d = [0usize, 390, 910, 1500].iter().map(|s| (i + MASK + 1 - s) & MASK).min().unwrap();
                (300. * (-(d as f32) / 46.).exp()) as i32
            })
            .collect();
        let swell = (0..=MASK)
            .map(|i| {
                let t = i as f32 / (MASK + 1) as f32 * std::f32::consts::TAU;
                ((t.sin() * 0.6 + (3. * t + 1.).sin() * 0.28 + (7. * t).sin() * 0.12) * 256.) as i32
            })
            .collect();
        Ok(Wall {
            offset: (0..w / 4 + 1).map(|_| rnd(&mut seed)).collect(),
            lit: bright.iter().map(|n| *n > 90).collect(),
            strip: Dib::new(w, BAND)?,
            w,
            h,
            map,
            edges,
            heat: (0.5, 0.5),
            primary: [1.; 3],
            warning: [1.; 3],
            second: [0; 3],
            danger: false,
            hue: vec![[0; 3]; w as usize],
            gain: vec![256; w as usize],
            swell,
            packet,
            now: Flow::default(),
            phase: [0., 700., 0., 0.],
            embers: vec![],
            seed,
        })
    }
    /// The wall slides toward the warning color only if `danger`.
    pub fn paint(&mut self, primary: u32, secondary: u32, warning: u32, danger: bool) {
        (self.primary, self.warning, self.danger) = (rgb(primary), rgb(warning), danger);
        self.second = rgb(secondary).map(|v| (v * 256.) as u32);
        self.columns();
    }
    /// Heat (0 to 1) at the left and right edge of the picture.
    pub fn set_heat(&mut self, left: f32, right: f32) {
        self.heat = (left.clamp(0., 1.), right.clamp(0., 1.));
        self.columns();
    }
    fn columns(&mut self) {
        for x in 0..self.w as usize {
            let t = ((x as f32 / self.w as f32 - 0.35) / 0.3).clamp(0., 1.);
            let l = self.heat.0 + (self.heat.1 - self.heat.0) * t;
            let c = if self.danger { mix(self.primary, self.warning, ((l - 0.7) / 0.3).max(0.)) } else { self.primary };
            self.hue[x] = c.map(|v| (v * 256.) as u32);
            self.gain[x] = (256. * (0.62 + 0.55 * l)) as i32;
        }
    }

    fn row(&self, out: &mut [u32], x0: i32, y: i32, m: &Motion) {
        if y < 0 || y >= self.h {
            return;
        }
        // The floor is a reflection, so it wobbles sideways, more toward the viewer.
        let depth = (y as f32 / self.h as f32 - FLOOR) / (1. - FLOOR);
        let slide = if depth > 0. && m.ripple > 0. {
            (m.ripple * (0.25 + depth) * ((y as f32 * 0.21 + m.wave).sin() + 0.6 * (y as f32 * 0.083 - m.wave * 0.7).sin())) as i32
        } else {
            0
        };
        let line = &self.map[(y * self.w) as usize..][..self.w as usize];
        let (ya, yb) = ((y as u32).wrapping_add(m.a), (y as u32).wrapping_mul(2).wrapping_add(m.b));
        let fall = if m.down { m.fall.wrapping_sub(y as u32) } else { m.fall.wrapping_add(y as u32) };
        // Gains change slowly, so they are worked out once for every four pixels.
        let first = (-x0).max(0) as usize;
        let last = out.len().min((self.w - x0).max(0) as usize);
        let mut i = first;
        while i < last {
            let x = x0 as usize + i;
            let n = (4 - x % 4).min(last - i);
            let src = |k: usize| line[((x + k) as i32 + slide).clamp(0, self.w - 1) as usize];
            let px: [[u8; 2]; 4] = std::array::from_fn(|k| if k < n { src(k) } else { [0; 2] });
            if px == [[0; 2]; 4] {
                out[i..i + n].fill(0);
                i += n;
                continue;
            }
            let ux = x as u32;
            let s = (self.swell[(ux.wrapping_mul(2).wrapping_add(ya)) as usize & MASK] + self.swell[(yb.wrapping_sub(ux)) as usize & MASK]) * m.breath >> 9;
            let f = self.packet[(fall.wrapping_add(self.offset[x >> 2])) as usize & MASK] * m.disk >> 8;
            let run = self.packet[(m.run.wrapping_sub(ux)) as usize & MASK] * m.net >> 8;
            let (gr, gb) = ((self.gain[x] + s + f).max(40) as u32, (235 + (s >> 1) + run).max(60) as u32);
            let (h, z) = (&self.hue[x], &self.second);
            // Four pixels side by side, written so the compiler uses vector instructions.
            let each = |f: &dyn Fn(usize) -> u32| -> [u32; 4] { [f(0), f(1), f(2), f(3)] };
            let red = each(&|k| px[k][0] as u32 * gr >> 8);
            let blue = each(&|k| px[k][1] as u32 * gb >> 8);
            // Light past full brightness burns toward white.
            let core = each(&|k| (red[k].max(255) - 255 + blue[k].max(255) - 255) >> 1);
            let c = |j: usize| each(&|k| ((red[k].min(255) * h[j] + blue[k].min(255) * z[j] >> 8) + core[k]).min(255));
            let (r, g, b) = (c(0), c(1), c(2));
            let done = each(&|k| r[k] << 16 | g[k] << 8 | b[k]);
            out[i..i + n].copy_from_slice(&done[..n]);
            i += n;
        }
    }
    /// The resting picture of `r`, into the top-left of `d`.
    pub fn tint(&self, d: &mut Dib, r: Px) {
        let dw = d.w as usize;
        let px = d.px();
        for y in 0..r.h {
            self.row(&mut px[y as usize * dw..][..r.w as usize], r.x, r.y + y, &STILL);
        }
    }
    pub fn show(&mut self, dc: HDC) {
        for y in (0..self.h).step_by(BAND as usize) {
            let r = Px { x: 0, y, w: self.w, h: BAND.min(self.h - y) };
            let mut d = std::mem::replace(&mut self.strip, Dib::new(1, 1).expect("small bitmap"));
            self.tint(&mut d, r);
            d.blit(dc, 0, y, r.w, r.h, 0, 0);
            self.strip = d;
        }
    }

    /// Advances by `dt` seconds and redraws the lit tiles outside `skip`. `amount` scales all motion.
    pub fn animate(&mut self, dc: HDC, f: &Flow, dt: f32, amount: f32, skip: &[Px]) {
        // Ease toward new readings, so a jump in load reads as a surge and not a cut.
        let k = (dt * 1.2).min(1.);
        let ease = |a: &mut f32, b: f32| *a += (b - *a) * k;
        ease(&mut self.now.net, f.net);
        ease(&mut self.now.net_in, f.net_in);
        ease(&mut self.now.disk, f.disk);
        ease(&mut self.now.reads, f.reads);
        ease(&mut self.now.page, f.page);
        ease(&mut self.now.heat, f.heat);
        let n = self.now;
        let scale = self.h as f32 / 1440.;
        let inward = if n.net_in >= 0.5 { 1. } else { -1. }; // downloads run left to right on both monitors
        for (p, v) in self.phase.iter_mut().zip([70. + 240. * n.heat, 45. + 150. * n.heat, (120. + 900. * n.disk) * scale, inward * (90. + 1100. * n.net) * scale]) {
            *p = (*p + v * dt).rem_euclid(65536.);
        }
        let m = Motion {
            breath: (amount * (34. + 46. * n.heat)) as i32,
            a: self.phase[0] as u32,
            b: self.phase[1] as u32,
            fall: self.phase[2] as u32,
            down: n.reads < 0.5, // writes run down into the wall, reads run up out of it
            disk: (amount * 256. * (0.1 + 0.9 * n.disk * n.disk)) as i32,
            run: self.phase[3] as u32,
            net: (amount * 256. * (0.15 + 1.1 * n.net * n.net)) as i32,
            ripple: amount * (0.8 + 9. * n.page * n.page) * scale,
            wave: self.phase[0] / 26.,
        };

        let tw = (self.w + BAND - 1) / BAND;
        let mut on = self.lit.clone();
        let mark = |e: &Ember, on: &mut Vec<bool>| {
            for (dx, dy) in [(-8., -8.), (8., -8.), (-8., 8.), (8., 8.)] {
                let (x, y) = ((e.x + dx) as i32, (e.y + dy) as i32);
                if x >= 0 && x < self.w && y >= 0 && y < self.h {
                    on[(y / BAND * tw + x / BAND) as usize] = true;
                }
            }
        };
        self.embers.iter().for_each(|e| mark(e, &mut on)); // where they were
        let want = (amount * 22. * n.disk * n.disk) as usize;
        if self.embers.len() < want && !self.edges.is_empty() {
            let e = self.edges[rnd(&mut self.seed) as usize % self.edges.len()];
            let mut u = || rnd(&mut self.seed) as f32 / u32::MAX as f32;
            let up = if u() < n.reads { -1. } else { 1. };
            self.embers.push(Ember { x: e.0 as f32, y: e.1 as f32, vx: (u() - 0.5) * 14., vy: up * (18. + 50. * u()) * scale, life: 1., size: 1.3 + 1.6 * u() });
        }
        let t = m.wave;
        for e in &mut self.embers {
            e.x += (e.vx + 9. * (t * 0.5 + e.y * 0.02).sin()) * dt;
            e.y += e.vy * dt;
            e.life -= dt * 0.38;
        }
        self.embers.retain(|e| e.life > 0.);
        self.embers.iter().for_each(|e| mark(e, &mut on)); // where they are

        let inside = |x: i32, y: i32| skip.iter().any(|r| x >= r.x && y >= r.y && x + BAND <= r.x + r.w && y + BAND <= r.y + r.h);
        let mut strip = std::mem::replace(&mut self.strip, Dib::new(1, 1).expect("small bitmap"));
        let glow = mix(self.primary, [1.; 3], 0.35);
        for ty in 0..self.h.div_ceil_i(BAND) {
            let (y0, bh) = (ty * BAND, BAND.min(self.h - ty * BAND));
            let mut tx = 0;
            while tx < tw {
                let live = |tx: i32| on[(ty * tw + tx) as usize] && !inside(tx * BAND, y0);
                if !live(tx) {
                    tx += 1;
                    continue;
                }
                let from = tx;
                while tx < tw && live(tx) {
                    tx += 1;
                }
                let (x0, x1) = (from * BAND, (tx * BAND).min(self.w));
                let px = strip.px();
                for y in 0..bh {
                    self.row(&mut px[(y * self.w + x0) as usize..(y * self.w + x1) as usize], x0, y0 + y, &m);
                }
                for e in &self.embers {
                    ember(px, self.w, (x0, x1), (y0, bh), e, glow);
                }
                strip.blit(dc, x0, y0, x1 - x0, bh, x0, 0);
            }
        }
        self.strip = strip;
    }
}

/// A soft round glow, added to what is there.
fn ember(px: &mut [u32], w: i32, xs: (i32, i32), (y0, h): (i32, i32), e: &Ember, c: [f32; 3]) {
    let fade = (e.life * 2.5).min(1.) * ((1. - e.life) * 6.).min(1.);
    for y in ((e.y - 7.) as i32).max(y0)..((e.y + 8.) as i32).min(y0 + h) {
        for x in ((e.x - 7.) as i32).max(xs.0)..((e.x + 8.) as i32).min(xs.1) {
            let d = (x as f32 - e.x).powi(2) + (y as f32 - e.y).powi(2);
            let a = fade * (-d / (2. * e.size * e.size)).exp();
            if a > 0.01 {
                let q = &mut px[((y - y0) * w + x) as usize];
                let ch = |sh: u32, v: f32| ((*q >> sh & 255) + (v * a * 255.) as u32).min(255) << sh;
                *q = ch(16, c[0]) | ch(8, c[1]) | ch(0, c[2]);
            }
        }
    }
}
fn rnd(s: &mut u32) -> u32 {
    *s ^= *s << 13;
    *s ^= *s >> 17;
    *s ^= *s << 5;
    *s
}
trait DivCeil {
    fn div_ceil_i(self, d: i32) -> i32;
}
impl DivCeil for i32 {
    fn div_ceil_i(self, d: i32) -> i32 {
        (self + d - 1) / d
    }
}
