//! Live markers glide over cached graph strips. Samples and the historical
//! distribution stay untouched, including when an animation is interrupted.
use crate::gfx::{mix, pack, rgb, Dib, Op, Px};
use std::time::Instant;
use windows::core::Result;
use windows::Win32::Graphics::Gdi::{BitBlt, HDC, SRCCOPY};

#[derive(Clone, Copy)]
struct Glide {
    from: f32,
    target: f32,
    start: Instant,
}

impl Glide {
    fn to(previous: Option<Self>, target: f32, now: Instant) -> Self {
        if let Some(prev) = previous {
            // Unrelated panel repaints must not restart a transition.
            if prev.target == target {
                return prev;
            }
        }
        Self {
            from: previous.map_or(target, |prev| prev.at(now)),
            target,
            start: now,
        }
    }
    fn at(self, now: Instant) -> f32 {
        let t = now.saturating_duration_since(self.start).as_secs_f32() / 0.5;
        if t >= 1. {
            return self.target;
        }
        self.from + (self.target - self.from) * t * t * (3. - 2. * t)
    }
}

struct Marker {
    row: usize,
    glide: Glide,
    shown: f32,
    top: usize,
    width: f32,
    color: u32,
    background: Vec<u32>,
}

impl Marker {
    // Restore the old pixels and draw at fractional X for subpixel motion.
    fn paint(&mut self, pixels: &mut [u32], stride: usize, x: f32) -> Px {
        let left = (self.shown.min(x) as usize).min(stride);
        let right = ((self.shown.max(x) + self.width).ceil() as usize).min(stride);
        let height = self.background.len() / stride;
        let color = rgb(self.color);
        for (j, src) in self.background.chunks_exact(stride).enumerate() {
            let at = (self.top + j) * stride;
            let dst = &mut pixels[at..at + stride];
            dst[left..right].copy_from_slice(&src[left..right]);
            for (k, p) in dst.iter_mut().enumerate().take(right).skip(x as usize) {
                let coverage = (x + self.width - k as f32).min(1.) - (x - k as f32).max(0.);
                if coverage <= 0. {
                    break;
                }
                *p = pack(mix(rgb(*p), color, coverage));
            }
        }
        self.shown = x;
        Px {
            x: left as i32,
            y: self.top as i32,
            w: (right - left) as i32,
            h: height as i32,
        }
    }
}

pub struct Overlay {
    bitmap: Dib,
    markers: Vec<Marker>,
}

impl Overlay {
    pub fn new(
        mut bitmap: Dib,
        ops: &[Op],
        scale: f32,
        previous: Option<&Self>,
        now: Instant,
    ) -> Self {
        let mut markers = Vec::new();
        let (stride, height) = (bitmap.w as usize, bitmap.h as usize);
        let pixels = bitmap.px();
        for op in ops {
            let &Op::Tick { row, x, y, col } = op else {
                continue;
            };
            let prior = previous.and_then(|p| p.markers.iter().find(|m| m.row == row));
            let glide = Glide::to(prior.map(|m| m.glide), x * scale, now);
            let top = ((y * scale).round() as usize).min(height);
            let bottom = (((y + 18.) * scale).round() as usize).min(height);
            let shown = glide.at(now);
            let mut marker = Marker {
                row,
                glide,
                shown,
                top,
                width: 6. * scale,
                color: col,
                background: pixels[top * stride..bottom * stride].to_vec(),
            };
            marker.paint(pixels, stride, shown);
            markers.push(marker);
        }
        Self { bitmap, markers }
    }

    pub fn moving(&self) -> bool {
        self.markers.iter().any(|m| m.shown != m.glide.target)
    }

    pub fn advance(&mut self, dc: HDC, panel: Px, now: Instant) -> Result<()> {
        if !self.moving() {
            return Ok(());
        }
        let src = self.bitmap.dc;
        let stride = self.bitmap.w as usize;
        let pixels = self.bitmap.px();
        for m in &mut self.markers {
            let x = m.glide.at(now);
            if x == m.shown {
                continue;
            }
            let r = m.paint(pixels, stride, x);
            unsafe {
                BitBlt(
                    dc,
                    panel.x + r.x,
                    panel.y + r.y,
                    r.w,
                    r.h,
                    Some(src),
                    r.x,
                    r.y,
                    SRCCOPY,
                )?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn frame_rate_independent_and_continuous_on_reversal() {
        let now = Instant::now();
        let t = |ms| now + Duration::from_millis(ms);
        let first = Glide::to(None, 10., now);
        let rising = Glide::to(Some(first), 110., now);
        assert_eq!(rising.at(now), 10.);
        assert_eq!(rising.at(t(250)), 60.);
        assert_eq!(Glide::to(Some(rising), 110., t(100)).at(t(500)), 110.);
        let falling = Glide::to(Some(rising), 5., t(250));
        assert_eq!(falling.at(t(250)), 60.);
        assert!(falling.at(t(400)) < 60. && falling.at(t(400)) > 5.);
        assert_eq!(falling.at(t(900)), 5.);
    }

    #[test]
    fn moving_markers_restore_the_graph_and_land_on_the_static_frame() {
        let start = Instant::now();
        let draw = |x, prior: Option<&Overlay>| {
            let mut d = Dib::new(160, 50).unwrap();
            for (j, px) in d.px().iter_mut().enumerate() {
                *px = 0x102030 + j as u32
            }
            Overlay::new(
                d,
                &[Op::Tick {
                    row: 2,
                    x,
                    y: 8.,
                    col: 0xff00ffcc,
                }],
                1.25,
                prior,
                start,
            )
        };
        let initial = draw(5., None);
        let mut next = draw(111., Some(&initial));
        let mut out = Dib::new(160, 50).unwrap();
        out.px().copy_from_slice(next.bitmap.px());
        let panel = Px {
            x: 0,
            y: 0,
            w: 160,
            h: 50,
        };
        for ms in [40, 87, 169, 250, 375, 501] {
            let time = start + Duration::from_millis(ms);
            next.advance(out.dc, panel, time).unwrap();
            let mut expected = draw(next.markers[0].shown / 1.25, None);
            assert!(out.px() == expected.bitmap.px(), "stale pixels at {ms} ms");
        }
        assert!(!next.moving());
        let mut instant = draw(111., None);
        assert!(!instant.moving());
        assert!(out.px() == instant.bitmap.px());
    }
}
