//! Small software-rendered overlay. Geometry and audio envelopes are time based.
//! The hot path uses stack arrays and the chamber's reusable DIB.
use super::Point;
use std::f32::consts::TAU;

#[derive(Clone)]
pub(super) struct Rotor {
    scale: f32,
    ice: u32,
    hot: u32,
    phase: [f32; 4],
    base: f32,
    bands: [f32; 3],
}

impl Rotor {
    pub fn new(scale: f32, ice: u32, hot: u32) -> Self {
        Self {
            scale,
            ice,
            hot,
            phase: [0.66, 0.94, 0.47, 0.86],
            base: 0.,
            bands: [0.; 3],
        }
    }

    pub fn resume(&mut self, previous: &Self) {
        self.phase = previous.phase;
        self.base = previous.base;
        self.bands = previous.bands;
    }

    pub fn advance(&mut self, dt: f32, motion: f32, bars: &[f32]) {
        if motion <= 0. {
            return;
        }
        // Logarithmic 45 Hz to 14 kHz bins. Split near 200 Hz and 2 kHz.
        let (lo, rest) = bars.split_at(bars.len() / 4);
        let (mid, hi) = rest.split_at(bars.len() * 5 / 12);
        for (env, band) in self.bands.iter_mut().zip([lo, mid, hi]) {
            let peak = band.iter().copied().fold(0., f32::max).min(1.);
            let rate = if peak > *env { 18. } else { 5. };
            *env += (peak * motion - *env) * (1. - (-rate * dt).exp());
        }
        let [bass, mid, high] = self.bands;
        let t = dt * motion;
        for (phase, speed) in self.phase.iter_mut().zip([
            0.115 + 0.14 * mid,
            -0.185 - 0.24 * high,
            0.32 + 0.55 * bass,
            -0.48 - 0.52 * mid,
        ]) {
            *phase = (*phase + t * speed).rem_euclid(TAU);
        }
        self.base = (self.base + t * (0.085 + 0.055 * bass)).rem_euclid(TAU);
    }

    pub fn paint(&self, px: &mut [u32], stride: usize) {
        let mut canvas = Canvas {
            px,
            stride,
            scale: self.scale,
        };
        let [bass, mid, high] = self.bands;
        let arc =
            |c: &mut Canvas, r: f32, start: f32, sweep: f32, col: u32, opacity: f32, width: f32| {
                let point = |angle: f32| (r * angle.cos(), 392. + r * 0.22 * angle.sin());
                let steps = (sweep * 28.).ceil() as usize;
                let mut last = point(start);
                for i in 1..=steps {
                    let next = point(start + sweep * i as f32 / steps as f32);
                    c.line(last, next, col, opacity, width);
                    last = next;
                }
            };
        let pulse = 20. * bass * bass;
        for radius in [245., 271., 297.] {
            arc(
                &mut canvas,
                radius + pulse,
                0.,
                TAU,
                self.ice,
                0.38 + 0.35 * mid,
                1.15,
            );
        }
        for i in 0..12 {
            let t = self.base + i as f32 * TAU / 12.;
            arc(
                &mut canvas,
                284. + pulse,
                t,
                0.33,
                self.ice,
                0.78 + 0.22 * high,
                3. + 3. * mid,
            );
            arc(
                &mut canvas,
                245. + pulse,
                t + 0.15,
                0.045,
                self.ice,
                0.8,
                4. + 6. * high,
            );
        }
        for t in [self.base, self.base + TAU / 2.] {
            arc(
                &mut canvas,
                325. + pulse,
                t,
                1.1,
                self.hot,
                0.1 + 0.15 * bass,
                10. + 4. * bass,
            );
            arc(
                &mut canvas,
                325. + pulse,
                t,
                1.1,
                self.hot,
                1.,
                3. + 3. * bass,
            );
        }
        for i in -5..=5 {
            let x = i as f32 * 24.;
            canvas.line((x, 185.), (x, 392.), self.ice, 0.11 + 0.17 * mid, 1.);
        }
        // Draw from the rear of the outer shell to the center and back out.
        let layers = [
            Layer::new(
                self.phase[0],
                0.40 + 0.07 * (self.phase[0] * 2.).sin(),
                1. + 0.042 * mid,
                self.ice,
                0.032,
            ),
            Layer::new(
                self.phase[1],
                0.18 + 0.25 * self.phase[1].sin(),
                0.64 + 0.055 * high,
                self.ice,
                0.059,
            ),
            Layer::new(
                self.phase[2],
                0.52 + 0.26 * self.phase[2].cos(),
                0.31 + 0.08 * bass,
                self.hot,
                0.44 + 0.17 * bass,
            ),
            Layer::new(
                self.phase[3],
                -0.3 + 0.43 * self.phase[3].cos(),
                0.17 + 0.052 * mid,
                0xffffe6cc,
                0.79,
            ),
        ];
        for front in [false, true] {
            for i in 0..4 {
                let idx = if front { 3 - i } else { i };
                layers[idx].paint(&mut canvas, idx, front, self.hot, high);
            }
        }
    }
}

// Positive camera-space Z recedes. Keep depth in each cube's own units
// so the inner shells get the same perspective cue as the outer one.
#[derive(Clone, Copy)]
struct Vertex {
    point: Point,
    depth: f32,
}

fn visibility(depth: f32) -> f32 {
    let t = ((depth + 0.45) / 1.65).clamp(0., 1.);
    1. - 0.78 * t * t * (3. - 2. * t)
}

struct Layer {
    yaw: Point,
    pitch: Point,
    size: f32,
    color: u32,
    alpha: f32,
}
impl Layer {
    fn new(yaw: f32, pitch: f32, size: f32, color: u32, alpha: f32) -> Self {
        Self {
            yaw: yaw.sin_cos(),
            pitch: pitch.sin_cos(),
            size,
            color,
            alpha,
        }
    }
    fn project(&self, [x, y, z]: [f32; 3]) -> Vertex {
        let (sy, cy) = self.yaw;
        let (sp, cp) = self.pitch;
        let (u, v) = (cy * x - sy * z, sy * x + cy * z);
        let depth = cp * v + sp * y;
        let k = 166. * self.size / (1. + depth * 0.115 * self.size);
        Vertex {
            point: (k * u, k * (cp * y - sp * v)),
            depth,
        }
    }
    fn paint(&self, c: &mut Canvas, index: usize, front: bool, hot: u32, high: f32) {
        for axis in 0..3 {
            for side in [-1., 1.] {
                let p = |u: f32, v: f32| {
                    let mut xyz = [side, u, v];
                    xyz.rotate_right(axis);
                    self.project(xyz)
                };
                let [a, b, d, e] = [p(-1., -1.), p(1., -1.), p(1., 1.), p(-1., 1.)];
                let (ax, ay) = a.point;
                let winding =
                    (b.point.0 - ax) * (e.point.1 - ay) - (b.point.1 - ay) * (e.point.0 - ax);
                if (winding * side < 0.) != front {
                    continue;
                }
                c.quad([a, b, d, e], self.color, self.alpha);
                if index == 0 {
                    for u in -4..4 {
                        for v in -4..4 {
                            let key = (u * 127 + v * 37 + axis as i32 * 13).rem_euclid(23);
                            if key > 4 {
                                continue;
                            }
                            let (x, y) = (u as f32 * 0.25, v as f32 * 0.25);
                            let (color, alpha) = if key == 0 {
                                (hot, 0.5 + 0.34 * high)
                            } else {
                                (self.color, 0.09 + key as f32 * 0.05 + 0.13 * high)
                            };
                            c.quad(
                                [
                                    p(x, y),
                                    p(x + 0.25, y),
                                    p(x + 0.25, y + 0.25),
                                    p(x, y + 0.25),
                                ],
                                color,
                                alpha,
                            );
                        }
                    }
                    for j in 1..8 {
                        let t = j as f32 * 0.25 - 1.;
                        c.edge(p(t, -1.), p(t, 1.), self.color, 0.31, 1.);
                        c.edge(p(-1., t), p(1., t), self.color, 0.31, 1.);
                    }
                }
                // Each of the twelve edges belongs to exactly one face here.
                for (a, b) in [(a, e), (b, d)] {
                    if index == 0 {
                        c.edge(a, b, self.color, 0.052, 16.);
                        c.edge(a, b, self.color, 0.16 + 0.12 * high, 6.);
                    }
                    c.edge(a, b, self.color, 1., if index == 0 { 2. } else { 1.5 });
                    for (x, y) in [(a, b), (b, a)] {
                        let end = Vertex {
                            point: (
                                x.point.0 + (y.point.0 - x.point.0) * 0.12,
                                x.point.1 + (y.point.1 - x.point.1) * 0.12,
                            ),
                            depth: x.depth + (y.depth - x.depth) * 0.12,
                        };
                        c.edge(x, end, 0xffdcfbff, 1., 3.);
                    }
                }
            }
        }
    }
}

struct Canvas<'a> {
    px: &'a mut [u32],
    stride: usize,
    scale: f32,
}

#[inline]
fn blend(dst: &mut u32, src: u32, alpha: u32) {
    let rb = 0xff00ff;
    let g = 0x00ff00;
    let back = 256 - alpha;
    *dst = ((((src & rb) * alpha + (*dst & rb) * back) >> 8) & rb)
        | ((((src & g) * alpha + (*dst & g) * back) >> 8) & g);
}

impl Canvas<'_> {
    fn map(&self, p: Point) -> Point {
        ((p.0 + 368.) * self.scale, (p.1 + 340.) * self.scale)
    }
    fn line(&mut self, a: Point, b: Point, color: u32, opacity: f32, width: f32) {
        self.stroke(a, b, color, [opacity; 2], width);
    }
    fn edge(&mut self, a: Vertex, b: Vertex, color: u32, opacity: f32, width: f32) {
        self.stroke(
            a.point,
            b.point,
            color,
            [opacity * visibility(a.depth), opacity * visibility(b.depth)],
            width,
        );
    }
    // Interpolate endpoint brightness along the projected edge, including glow.
    fn stroke(&mut self, a: Point, b: Point, color: u32, mut opacity: [f32; 2], width: f32) {
        let ((mut x, mut y), (mut u, mut v)) = (self.map(a), self.map(b));
        let steep = (v - y).abs() > (u - x).abs();
        if steep {
            std::mem::swap(&mut x, &mut y);
            std::mem::swap(&mut u, &mut v);
        }
        if u < x {
            std::mem::swap(&mut x, &mut u);
            std::mem::swap(&mut y, &mut v);
            opacity.swap(0, 1);
        }
        if u - x < 0.001 {
            return;
        }
        let slope = (v - y) / (u - x);
        let half = (width * self.scale * (1. + slope * slope).sqrt()).max(0.8) * 0.5;
        let (major, minor) = if steep {
            (self.stride, 1)
        } else {
            (1, self.stride)
        };
        let alpha_step = (opacity[1] - opacity[0]) * 255. / (u - x);
        for i in x.round() as usize..u.round() as usize {
            let distance = i as f32 + 0.5 - x;
            let center = y + distance * slope;
            let alpha = (opacity[0] * 255. + distance * alpha_step).clamp(0., 255.);
            let (lo, hi) = (center - half, center + half);
            for j in lo as usize..hi.ceil() as usize {
                let coverage = hi.min(j as f32 + 1.) - lo.max(j as f32);
                if let Some(pixel) = self.px.get_mut(i * major + j * minor) {
                    blend(pixel, color, (alpha * coverage) as u32);
                }
            }
        }
    }
    fn quad(&mut self, vertices: [Vertex; 4], color: u32, opacity: f32) {
        let depth = (vertices[0].depth + vertices[2].depth) * 0.5;
        let opacity = opacity * visibility(depth);
        let points = vertices.map(|p| self.map(p.point));
        let top = points.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
        let bottom = points.iter().map(|p| p.1).fold(0., f32::max);
        let alpha = (opacity * 256.) as u32;
        for i in top.round() as usize..bottom.round() as usize {
            let y = i as f32 + 0.5;
            let (mut left, mut right) = (f32::INFINITY, 0f32);
            for j in 0..4 {
                let (a, b) = (points[j], points[(j + 1) % 4]);
                if (a.1 <= y) != (b.1 <= y) {
                    let x = a.0 + (b.0 - a.0) * (y - a.1) / (b.1 - a.1);
                    left = left.min(x);
                    right = right.max(x);
                }
            }
            if left < right {
                let offset = i * self.stride;
                let row = &mut self.px[offset..offset + self.stride];
                for dst in &mut row[left.round() as usize..right.round() as usize] {
                    blend(dst, color, alpha);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pixels(r: &Rotor) -> Vec<u32> {
        let mut px = vec![0; 736 * 824];
        r.paint(&mut px, 736);
        px
    }
    #[test]
    fn rotating_edges_fade_at_the_far_end_in_both_directions() {
        let layer = Layer::new(0., 0., 1., 0, 1.);
        let near = layer.project([1., 0., -1.]);
        let far = layer.project([1., 0., 1.]);
        assert!(visibility(near.depth) > 3. * visibility(far.depth));
        let rotated = Layer::new(std::f32::consts::PI, 0., 0.17, 0, 1.);
        assert!(visibility(rotated.project([1., 0., -1.]).depth) < 0.35);
        for (a, b) in [(near, far), (far, near)] {
            let mut px = vec![0; 736 * 824];
            let mut c = Canvas {
                px: &mut px,
                stride: 736,
                scale: 1.,
            };
            c.edge(a, b, 0xffffff, 1., 2.);
            let sample = |x: usize| px[340 * 736 + 368 + x] & 255;
            assert!(sample(183) > sample(167) && sample(167) > sample(151));
        }
    }
    #[test]
    fn silent_motion_has_four_rates_and_a_slower_base() {
        let mut r = Rotor::new(1., 0xff19d3ff, 0xffff2e4d);
        let initial = r.clone();
        r.advance(1., 1., &[]);
        let mut rates = [0.; 4];
        for (i, rate) in rates.iter_mut().enumerate() {
            *rate = (r.phase[i] - initial.phase[i]).abs();
            assert!(*rate > r.base && r.base > 0.);
        }
        rates.sort_by(f32::total_cmp);
        assert!(rates.windows(2).all(|v| v[1] - v[0] > 0.01));
        let frame = pixels(&r);
        let mut paused = r.clone();
        paused.advance(0.1, 0., &[1.; 40]);
        assert_eq!(pixels(&paused), frame);
        let mut other = Rotor::new(1., 0xff19d3ff, 0xffff2e4d);
        other.resume(&r);
        assert_eq!(pixels(&other), frame);
        let still = pixels(&initial);
        let split = 650 * 736;
        assert!(still[..split] != frame[..split] && still[split..] != frame[split..]);
    }
    #[test]
    fn output_bands_change_both_cube_and_ring_and_release_in_silence() {
        let r = Rotor::new(1., 0xff19d3ff, 0xffff2e4d);
        let mut quiet = r.clone();
        quiet.advance(0.05, 1., &[]);
        let silent = pixels(&quiet);
        for (band, bin) in [3, 18, 33].into_iter().enumerate() {
            let mut sound = r.clone();
            let mut level = [0.; 40];
            level[bin] = 1.;
            sound.advance(0.05, 1., &level);
            assert!(sound.bands[band] > 0.5);
            let frame = pixels(&sound);
            let split = 650 * 736;
            assert!(silent[..split] != frame[..split] && silent[split..] != frame[split..]);
            for _ in 0..50 {
                sound.advance(0.04, 1., &[])
            }
            assert!(sound.bands.iter().all(|v| *v < 0.001));
        }
    }
    #[test]
    fn rotations_stay_inside_buffer_at_fractional_scale() {
        let mut r = Rotor::new(0.375, 0xff19d3ff, 0xffff2e4d);
        let mut px = vec![0; 276 * 309];
        for _ in 0..120 {
            r.advance(0.2, 1., &[1.; 40]);
            px.fill(0);
            r.paint(&mut px, 276);
            assert!(px
                .as_chunks::<276>()
                .0
                .iter()
                .all(|row| row[0] == 0 && row[275] == 0));
            assert!(px[..276]
                .iter()
                .chain(&px[px.len() - 276..])
                .all(|v| *v == 0));
        }
    }
}
