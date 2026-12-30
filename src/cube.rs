//! A fixed perspective chamber. Project once on rebuild, then blit only damaged regions.
use crate::{city::Colors, gfx::*};
use windows::core::Result;
type Point = (f32, f32);

struct Room {
    ops: Vec<Op>,
    ice: u32,
    hot: u32,
    center: Point,
}
fn tint(c: u32, a: u32) -> u32 {
    c & 0xffffff | a << 24
}
fn lerp(a: Point, b: Point, t: f32) -> Point {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}
impl Room {
    fn line(&mut self, a: Point, b: Point, col: u32, w: f32) {
        self.ops.push(Op::Line {
            pts: vec![a, b],
            col,
            w,
        });
    }
    fn glow(&mut self, a: Point, b: Point, col: u32, w: f32) {
        for (size, alpha) in [(11., 7), (5., 17), (2., 47), (1., 245)] {
            self.line(a, b, tint(col, alpha), w * size);
        }
    }
    fn area(&mut self, pts: Vec<Point>, col: u32) {
        self.ops.push(Op::Area { pts, col });
    }
    fn ring(&mut self, radius: f32, depth: f32, lo: f32, hi: f32, col: u32, w: f32) {
        let (x, y) = self.center;
        let pts = (0..=120)
            .map(|i| {
                let a = (lo + (hi - lo) * i as f32 / 120.).to_radians();
                (x + radius * a.cos(), y + depth + radius * 0.22 * a.sin())
            })
            .collect();
        self.ops.push(Op::Line { pts, col, w });
    }
    fn room(&mut self, width: f32, height: f32) {
        let (cx, cy) = self.center;
        let ice = self.ice;
        // Each successive section lies one unit farther down the camera axis.
        let at = |z: f32, u: f32, v: f32| (cx + u * 1640. / z, cy + v * 1000. / z);
        for d in 0..26 {
            let z = 1. + d as f32 * 0.19;
            let a = if d % 4 == 0 { 82 } else { 29 };
            let col = tint(ice, a);
            for sign in [-1., 1.] {
                self.line(at(z, -1., sign), at(z, 1., sign), col, 1.);
                self.line(at(z, sign, -1.), at(z, sign, 1.), col, 1.);
                if d % 4 == 0 {
                    for t in [-0.96, 0.96] {
                        self.line(at(z, t, -1.), at(z, t, 1.), tint(ice, 38), 3.);
                        self.line(
                            at(z, t * 0.58, sign),
                            at(z, t * 0.91, sign),
                            tint(ice, 124),
                            2.,
                        );
                    }
                }
            }
        }
        for i in -16i32..=16 {
            let t = i as f32 / 16.;
            for sign in [-1., 1.] {
                self.line(at(1., t, sign), at(5.75, t, sign), tint(ice, 50), 1.);
                self.line(at(1., sign, t), at(5.75, sign, t), tint(ice, 39), 1.);
                if i.abs() == 16 {
                    self.glow(at(1.6, t, sign), at(3.5, t, sign), ice, 1.8);
                }
                if i.abs() == 6 {
                    self.glow(at(1., t, sign), at(2.1, t, sign), ice, 3.);
                    self.line(at(2.1, t, sign), at(3.8, t, sign), tint(ice, 150), 1.);
                }
            }
        }
        for sign in [-1., 1.] {
            let x = if sign < 0. { 26. } else { width - 26. };
            self.line((x, 32.), (x, height - 32.), tint(ice, 72), 1.);
            for i in 0..=68 {
                let y = 44. + i as f32 * (height - 88.) / 68.;
                let len = if i % 4 == 0 { 12. } else { 4. };
                self.line((x, y), (x - sign * len, y), tint(ice, 135), 1.4);
            }
        }
        for i in 0..=100 {
            let x = cx - 280. + 5.6 * i as f32;
            let h = if i % 10 == 0 { 18. } else { 6. };
            self.line((x, 38.), (x, 38. + h), tint(ice, 123), 1.5);
        }
        self.area(vec![(cx - 8., 23.), (cx + 8., 23.), (cx, 36.)], self.hot);
        for i in 0..3 {
            self.ring(245. + i as f32 * 26., 340., 0., 360., tint(ice, 98), 1.);
        }
        for i in 0..12 {
            let t = i as f32 * 30.;
            self.ring(284., 340., t, t + 19., tint(ice, 207), 3.);
        }
        self.ring(325., 340., 10., 73., self.hot, 3.);
        self.ring(325., 340., 190., 253., self.hot, 3.);
        for i in -5..=5 {
            let x = cx + i as f32 * 24.;
            self.line((x, cy + 150.), (x, cy + 340.), tint(ice, 29), 1.);
        }
    }
    fn core(&mut self) {
        let (cx, cy) = self.center;
        // A yawed box viewed from above. Far faces are visible through the front glass.
        let project = |x: f32, y: f32, z: f32| {
            let (u, v) = (0.788 * x - 0.616 * z, 0.616 * x + 0.788 * z);
            let k = 166. / (1. + (0.92 * v + 0.392 * y) * 0.115);
            (cx + k * u, cy + k * (0.92 * y - 0.392 * v))
        };
        let ice = self.ice;
        for (size, col, fill) in [
            (1.0, ice, 8),
            (0.72, ice, 14),
            (0.32, self.hot, 128),
            (0.20, 0xffffe6cc, 196),
        ] {
            for axis in 0..3 {
                for side in [-1., 1.] {
                    let p = |u: f32, v: f32| {
                        let mut xyz = [side * size, u * size, v * size];
                        xyz.rotate_right(axis);
                        project(xyz[0], xyz[1], xyz[2])
                    };
                    let pts = vec![p(-1., -1.), p(1., -1.), p(1., 1.), p(-1., 1.)];
                    self.area(pts, tint(col, fill));
                    for i in 0..=8 {
                        let t = i as f32 / 4. - 1.;
                        let (a, b) = (p(t, -1.), p(t, 1.));
                        if i == 0 || i == 8 {
                            if size == 1. {
                                self.glow(a, b, col, 2.);
                            } else {
                                self.line(a, b, tint(col, 160), 1.25);
                            }
                            self.line(a, lerp(a, b, 0.11), 0xffd3fcff, 3.);
                            self.line(b, lerp(b, a, 0.11), 0xffd3fcff, 3.);
                        } else if size == 1. {
                            self.line(a, b, tint(col, 71), 1.);
                            self.line(p(-1., t), p(1., t), tint(col, 71), 1.);
                        }
                    }
                    if size == 1. {
                        for u in -4..4 {
                            for v in -4..4 {
                                let key = (u * 127 + v * 37 + axis as i32 * 13).rem_euclid(23);
                                if key > 4 {
                                    continue;
                                }
                                let (x, y) = (u as f32 * 0.25, v as f32 * 0.25);
                                let color = if key == 0 {
                                    tint(self.hot, 150)
                                } else {
                                    tint(ice, 24 + key as u32 * 12)
                                };
                                self.area(
                                    vec![
                                        p(x, y),
                                        p(x + 0.24, y),
                                        p(x + 0.24, y + 0.24),
                                        p(x, y + 0.24),
                                    ],
                                    color,
                                );
                            }
                        }
                    }
                }
            }
        }
        for sign in [-1., 1.] {
            let x = cx + sign * 302.;
            for i in -6..=6 {
                let y = cy + i as f32 * 14.;
                self.line(
                    (x, y),
                    (x + sign * if i == 0 { 27. } else { 8. }, y),
                    tint(ice, 168),
                    1.5,
                );
            }
        }
    }
}

pub fn render(
    ink: &Ink,
    w: i32,
    h: i32,
    c: Colors,
    slots: impl Iterator<Item = Px>,
) -> Result<Dib> {
    let mut image = Dib::new(w, h)?;
    let scale = (w as f32 / 2560.).min(h as f32 / 1440.);
    let (width, height) = (w as f32 / scale, h as f32 / scale);
    let (cx, cy) = (width * 0.46, height * 0.46);
    let mut room = Room {
        ops: vec![],
        ice: c.secondary,
        hot: c.primary,
        center: (cx, cy),
    };
    let accent = rgb(c.secondary);
    // Diffuse light behind the suspended core, with a soft reflection below it.
    for (y, row) in image.px().chunks_mut(w as usize).enumerate() {
        let dy = y as f32 / scale - cy;
        for (x, pixel) in row.iter_mut().enumerate() {
            let dx = x as f32 / scale - cx;
            let light = 0.19 / (1. + (dx * dx + dy * dy) / 83000.)
                + 0.07 / (1. + (dx * dx + 12. * (dy - 340.).powi(2)) / 68000.);
            let grain = ((x * 719 + y * 613 + x * y * 31) % 37) as f32 / 3100.;
            *pixel = pack(mix([0.004, 0.012, 0.027], accent, light + grain));
        }
    }
    room.room(width, height);
    room.core();
    for r in slots {
        let left = (r.x + r.w / 2) < w / 2;
        let (a, b) = if left {
            (0., r.x as f32 / scale)
        } else {
            (width, (r.x + r.w) as f32 / scale)
        };
        for y in [r.y + 32, r.y + r.h - 32] {
            let y = y as f32 / scale;
            room.line((a, y), (b, y), 0xff02060c, 24.);
            room.glow((a, y), (b, y), c.secondary, 2.);
            room.line((b, y - 18.), (b, y + 18.), c.primary, 6.);
        }
    }
    ink.draw(&mut image, (0., 0.), scale, &room.ops)?;
    Ok(image)
}
