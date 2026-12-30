//! Cache the chamber. Only the projected glass and its base change between frames.
mod rotor;
use crate::{city::Colors, gfx::*};
use std::{cell::RefCell, rc::Rc, time::Instant};
use windows::core::Result;
use windows::Win32::Graphics::Gdi::HDC;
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
            let x = if sign < 0. { 6. } else { width - 6. };
            self.line((x, 32.), (x, height - 32.), tint(ice, 72), 1.);
            for i in 0..=68 {
                let y = 44. + i as f32 * (height - 88.) / 68.;
                let len = if i % 4 == 0 { 8. } else { 3. };
                self.line((x, y), (x - sign * len, y), tint(ice, 135), 1.4);
            }
        }
        for i in 0..=100 {
            let x = cx - 280. + 5.6 * i as f32;
            let h = if i % 10 == 0 { 18. } else { 6. };
            self.line((x, 20.), (x, 20. + h), tint(ice, 123), 1.5);
        }
        self.area(vec![(cx - 8., 5.), (cx + 8., 5.), (cx, 18.)], self.hot);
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

struct Overlay {
    frame: Dib,
    rotor: rotor::Rotor,
    last: Option<Instant>,
}

impl Overlay {
    fn draw(&mut self, room: &Dib, r: Px) {
        room.blit(self.frame.dc, 0, 0, r.w, r.h, r.x, r.y);
        self.rotor.paint(self.frame.px(), r.w as usize);
    }
}

pub struct Chamber {
    room: Dib,
    area: Px,
    overlay: Rc<RefCell<Overlay>>,
}
impl Chamber {
    // Compare only at rebuild. Custom panel rails can cross the animated
    // area, so equal resolution alone does not guarantee identical pixels.
    pub fn share_if_equal(&mut self, other: &mut Self) -> bool {
        if (self.room.w, self.room.h) != (other.room.w, other.room.h) {
            return false;
        }
        let r = self.area;
        let stride = self.room.w as usize;
        let a = self.room.px();
        let b = other.room.px();
        for y in r.y..r.y + r.h {
            let start = y as usize * stride + r.x as usize;
            let span = start..start + r.w as usize;
            if a[span.clone()] != b[span] {
                return false;
            }
        }
        self.overlay = Rc::clone(&other.overlay);
        true
    }
    pub fn resume(&mut self, previous: &Self) {
        let mut layer = self.overlay.borrow_mut();
        layer.rotor.resume(&previous.overlay.borrow().rotor);
        layer.draw(&self.room, self.area);
    }
    pub fn tint(&self, d: &Dib, r: Px) {
        self.room.blit(d.dc, 0, 0, r.w, r.h, r.x, r.y);
    }
    fn present(&self, dc: HDC) {
        let r = self.area;
        self.overlay
            .borrow()
            .frame
            .blit(dc, r.x, r.y, r.w, r.h, 0, 0);
    }
    pub fn show(&self, dc: HDC) {
        self.room.blit(dc, 0, 0, self.room.w, self.room.h, 0, 0);
        self.present(dc);
    }
    fn update(&self, tick: Instant, dt: f32, motion: f32, bars: &[f32]) {
        let mut overlay = self.overlay.borrow_mut();
        if overlay.last != Some(tick) {
            overlay.last = Some(tick);
            overlay.rotor.advance(dt, motion, bars);
            overlay.draw(&self.room, self.area);
        }
    }
    pub fn animate(&self, dc: HDC, tick: Instant, dt: f32, motion: f32, bars: &[f32]) {
        self.update(tick, dt, motion, bars);
        self.present(dc);
    }
}

pub fn render(
    ink: &Ink,
    w: i32,
    h: i32,
    c: Colors,
    slots: impl Iterator<Item = Px>,
) -> Result<Chamber> {
    let mut image = Dib::new(w, h)?;
    let scale = (w as f32 / 2560.).min(h as f32 / 1440.);
    let (width, height) = (w as f32 / scale, h as f32 / scale);
    let (cx, cy) = (width * 0.5, height * 0.46);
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
                + 0.07 / (1. + (dx * dx + 12. * (dy - 392.).powi(2)) / 68000.);
            let grain = ((x * 719 + y * 613 + x * y * 31) % 37) as f32 / 3100.;
            *pixel = pack(mix([0.004, 0.012, 0.027], accent, light + grain));
        }
    }
    room.room(width, height);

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
    // Margin includes the widest bass pulse and the antialiased edge glow.
    let area = Px {
        x: ((cx - 368.) * scale).floor() as i32,
        y: ((cy - 340.) * scale).floor() as i32,
        w: (736. * scale).ceil() as i32,
        h: (824. * scale).ceil() as i32,
    };
    let mut overlay = Overlay {
        frame: Dib::new(area.w, area.h)?,
        rotor: rotor::Rotor::new(scale, c.secondary, c.primary),
        last: None,
    };
    overlay.draw(&image, area);
    Ok(Chamber {
        room: image,
        area,
        overlay: Rc::new(RefCell::new(overlay)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn chamber() -> Chamber {
        let area = Px {
            x: 2,
            y: 2,
            w: 184,
            h: 206,
        };
        let mut room = Dib::new(188, 210).unwrap();
        room.px().fill(0);
        Chamber {
            room,
            area,
            overlay: Rc::new(RefCell::new(Overlay {
                frame: Dib::new(184, 206).unwrap(),
                rotor: rotor::Rotor::new(0.25, 0xff19d3ff, 0xffff2e4d),
                last: None,
            })),
        }
    }
    #[test]
    fn matched_screens_advance_once_even_if_either_is_hidden() {
        let (mut a, mut b) = (chamber(), chamber());
        b.room.px()[1000] = 123;
        assert!(!a.share_if_equal(&mut b));
        b.room.px()[1000] = 0;
        assert!(a.share_if_equal(&mut b));
        let tick = Instant::now();
        a.update(tick, 0.1, 1., &[]);
        let pixels = a.overlay.borrow_mut().frame.px().to_vec();
        b.update(tick, 0.1, 1., &[]);
        assert!(pixels == b.overlay.borrow_mut().frame.px());
        b.update(tick + std::time::Duration::from_millis(100), 0.1, 1., &[]);
        assert!(pixels != a.overlay.borrow_mut().frame.px());
    }
}
