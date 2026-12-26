//! CPU-only drawing: GDI bitmaps for pixels, Direct2D's software target for text and lines.
//! Nothing here creates a GPU device.
use std::path::Path;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows_numerics::{Matrix3x2, Vector2};

/// A top-down 32-bit bitmap selected into its own memory DC.
pub struct Dib {
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    pub w: i32,
    pub h: i32,
}

impl Dib {
    pub fn new(w: i32, h: i32) -> Result<Dib> {
        let (w, h) = (w.max(1), h.max(1));
        unsafe {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, bmp.into());
            Ok(Dib { dc, bmp, old, bits: bits as *mut u32, w, h })
        }
    }
    pub fn px(&mut self) -> &mut [u32] {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize)
        }
    }
    /// Copies a rectangle of this bitmap to `dst`.
    pub fn blit(&self, dst: HDC, dx: i32, dy: i32, w: i32, h: i32, sx: i32, sy: i32) {
        if w > 0 && h > 0 {
            unsafe {
                let _ = BitBlt(dst, dx, dy, w, h, Some(self.dc), sx, sy, SRCCOPY);
            }
        }
    }
    pub fn save_bmp(&mut self, path: &Path) -> std::io::Result<()> {
        let (w, h) = (self.w, self.h);
        let size = (w * h * 4) as u32;
        let mut out = Vec::with_capacity(size as usize + 54);
        out.extend_from_slice(b"BM");
        for v in [size + 54, 0, 54, 40, w as u32, (-h) as u32, 1 | 32 << 16, 0, size, 0, 0, 0, 0] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        self.px().iter().for_each(|p| out.extend_from_slice(&p.to_le_bytes()));
        std::fs::write(path, out)
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Px {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Decodes `path`, scales it to cover `full`, and returns the `view` part of that.
pub fn load_cover(path: &Path, full: (i32, i32), view: Px) -> Result<Dib> {
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let dec = wic.CreateDecoderFromFilename(
            &HSTRING::from(path),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = dec.GetFrame(0)?;
        let (mut iw, mut ih) = (0, 0);
        frame.GetSize(&mut iw, &mut ih)?;
        let s = (full.0 as f64 / iw as f64).max(full.1 as f64 / ih as f64);
        let (sw, sh) = ((iw as f64 * s).ceil() as u32, (ih as f64 * s).ceil() as u32);
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(&frame, sw, sh, WICBitmapInterpolationModeFant)?;
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(&scaler, &GUID_WICPixelFormat32bppBGR, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let rc = WICRect {
            X: (sw as i32 - full.0) / 2 + view.x,
            Y: (sh as i32 - full.1) / 2 + view.y,
            Width: view.w,
            Height: view.h,
        };
        let mut d = Dib::new(view.w, view.h)?;
        let px = d.px();
        let bytes = std::slice::from_raw_parts_mut(px.as_mut_ptr() as *mut u8, px.len() * 4);
        conv.CopyPixels(&rc, view.w as u32 * 4, bytes)?;
        Ok(d)
    }
}

pub fn rgb(p: u32) -> [f32; 3] {
    [(p >> 16 & 255) as f32 / 255., (p >> 8 & 255) as f32 / 255., (p & 255) as f32 / 255.]
}
pub fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Font {
    /// Large readings, display family
    Big,
    /// Headings and buttons, display family
    Head,
    /// Everything you read, text family
    Text,
    Bold,
}

/// Drawing is recorded first, so an unchanged panel costs a comparison and no pixels.
#[derive(PartialEq)]
pub enum Op {
    Text { s: String, x: f32, y: f32, size: f32, col: u32, font: Font, right: bool },
    Rect { x: f32, y: f32, w: f32, h: f32, col: u32 },
    Line { pts: Vec<(f32, f32)>, col: u32, w: f32 },
    Area { pts: Vec<(f32, f32)>, col: u32 },
}

pub struct Ink {
    dw: IDWriteFactory5,
    bundled: Option<IDWriteFontCollection1>,
    text: HSTRING,
    display: HSTRING,
    rt: ID2D1DCRenderTarget,
    d2d: ID2D1Factory,
}

impl Ink {
    /// Fonts in `dir` are used from there, without being installed.
    pub fn new(dir: &Path, text: &str, display: &str) -> Result<Ink> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let rt = d2d.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            })?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let dw: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let load = || -> Result<IDWriteFontCollection1> {
                let set = dw.CreateFontSetBuilder()?;
                for e in std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "ttf" || x == "otf")) {
                    set.AddFontFile(&dw.CreateFontFileReference(&HSTRING::from(e.path().as_path()), None)?)?;
                }
                dw.CreateFontCollectionFromFontSet(&set.CreateFontSet()?)
            };
            let bundled = load().ok();
            Ok(Ink { dw, bundled, text: text.into(), display: display.into(), rt, d2d })
        }
    }

    fn layout(&self, s: &str, size: f32, font: Font) -> Result<IDWriteTextLayout> {
        let (family, weight) = match font {
            Font::Big => (&self.display, 300),
            Font::Head => (&self.display, 600),
            Font::Text => (&self.text, 400),
            Font::Bold => (&self.text, 700),
        };
        unsafe {
            // Bundled fonts first, then installed ones. An unknown name falls back to the Windows UI font.
            let (mut i, mut ours) = (0, BOOL(0));
            if let Some(c) = &self.bundled {
                c.FindFamilyName(family, &mut i, &mut ours)?;
            }
            let from: Option<IDWriteFontCollection> = if ours.as_bool() { self.bundled.as_ref().map(|c| c.cast()).transpose()? } else { None };
            let f = self.dw.CreateTextFormat(family, from.as_ref(), DWRITE_FONT_WEIGHT(weight), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            self.dw.CreateTextLayout(&s.encode_utf16().collect::<Vec<_>>(), &f, 4000., 400.)
        }
    }
    pub fn width(&self, s: &str, size: f32, font: Font) -> f32 {
        let mut m = DWRITE_TEXT_METRICS::default();
        if let Ok(l) = self.layout(s, size, font) {
            unsafe { l.GetMetrics(&mut m).ok() };
        }
        m.widthIncludingTrailingWhitespace
    }

    /// Rasterizes `ops` (design units) onto `d`, whose top-left is `origin` in design units.
    pub fn draw(&self, d: &Dib, origin: (f32, f32), scale: f32, ops: &[Op]) -> Result<()> {
        unsafe {
            let rt = &self.rt;
            rt.BindDC(d.dc, &RECT { left: 0, top: 0, right: d.w, bottom: d.h })?;
            rt.BeginDraw();
            rt.SetTransform(&Matrix3x2 { M11: scale, M12: 0., M21: 0., M22: scale, M31: -origin.0 * scale, M32: -origin.1 * scale });
            for op in ops {
                let (Op::Text { col, .. } | Op::Rect { col, .. } | Op::Line { col, .. } | Op::Area { col, .. }) = op;
                let [r, g, b] = rgb(*col);
                let a = (col >> 24) as f32 / 255.;
                let brush = rt.CreateSolidColorBrush(&D2D1_COLOR_F { r, g, b, a }, None)?;
                match op {
                    Op::Text { s, x, y, size, font, right, .. } => {
                        let l = self.layout(s, *size, *font)?;
                        let mut lm = [DWRITE_LINE_METRICS::default()];
                        let mut n = 0;
                        l.GetLineMetrics(Some(&mut lm), &mut n)?;
                        let mut m = DWRITE_TEXT_METRICS::default();
                        l.GetMetrics(&mut m)?;
                        let x = if *right { x - m.width } else { *x };
                        rt.DrawTextLayout(Vector2 { X: x, Y: y - lm[0].baseline }, &l, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                    }
                    Op::Rect { x, y, w, h, .. } => {
                        rt.FillRectangle(&D2D_RECT_F { left: *x, top: *y, right: x + w, bottom: y + h }, &brush)
                    }
                    Op::Line { pts, .. } | Op::Area { pts, .. } if pts.len() > 1 => {
                        let area = matches!(op, Op::Area { .. });
                        let g = self.d2d.CreatePathGeometry()?;
                        let sink = g.Open()?;
                        sink.BeginFigure(Vector2 { X: pts[0].0, Y: pts[0].1 }, if area { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW });
                        for p in &pts[1..] {
                            sink.AddLine(Vector2 { X: p.0, Y: p.1 });
                        }
                        sink.EndFigure(if area { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
                        sink.Close()?;
                        match op {
                            Op::Line { w, .. } => rt.DrawGeometry(&g, &brush, *w, None),
                            _ => rt.FillGeometry(&g, &brush, None),
                        }
                    }
                    _ => {}
                }
            }
            rt.EndDraw(None, None)
        }
    }
}
