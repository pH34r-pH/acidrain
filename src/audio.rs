//! What the speakers are playing, as spectrum bars. Reads the output mix, never the microphone.
use std::f32::consts::PI;
use windows::core::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

const N: usize = 2048;

struct Tap {
    client: IAudioClient,
    cap: IAudioCaptureClient,
    ch: usize,
    rate: f32,
    id: String,
}

pub struct Audio {
    tap: Option<Tap>,
    ring: Vec<f32>,
    pos: usize,
    window: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
    heard: u32,
    gain: f32,
    pub bars: Vec<f32>,
}

fn device() -> Result<(IMMDevice, String)> {
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let d = e.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let raw = d.GetId()?;
        let id = raw.to_string().unwrap_or_default();
        CoTaskMemFree(Some(raw.0 as _));
        Ok((d, id))
    }
}

impl Tap {
    fn open() -> Result<Tap> {
        unsafe {
            let (d, id) = device()?;
            let client: IAudioClient = d.Activate(CLSCTX_ALL, None)?;
            let f = client.GetMixFormat()?;
            let (ch, rate, bits) = ((*f).nChannels as usize, (*f).nSamplesPerSec as f32, (*f).wBitsPerSample);
            let r = client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 5_000_000, 0, f, None);
            CoTaskMemFree(Some(f as _));
            r?;
            if bits != 32 {
                return Err(Error::from_hresult(HRESULT(0x88890008u32 as i32)));
            }
            let cap = client.GetService()?;
            client.Start()?;
            Ok(Tap { client, cap, ch, rate, id })
        }
    }
}

impl Audio {
    pub fn new(bars: usize) -> Audio {
        Audio {
            tap: None,
            ring: vec![0.; N],
            pos: 0,
            window: (0..N).map(|i| 0.5 - 0.5 * (2. * PI * i as f32 / N as f32).cos()).collect(),
            re: vec![0.; N],
            im: vec![0.; N],
            heard: 0,
            gain: 0.,
            bars: vec![0.; bars],
        }
    }

    /// Follows the default output device. Call every few seconds.
    pub fn follow(&mut self) {
        let now = device().map(|d| d.1).unwrap_or_default();
        if self.tap.as_ref().map_or(true, |t| t.id != now) {
            self.stop();
            self.tap = Tap::open().ok();
        }
    }
    pub fn stop(&mut self) {
        if let Some(t) = self.tap.take() {
            unsafe { t.client.Stop().ok() };
        }
        self.ring.fill(0.);
        self.bars.fill(0.);
        self.heard = 0;
    }

    /// Drains new samples and updates `bars`. Returns false when it is quiet and the bars have settled.
    pub fn poll(&mut self) -> bool {
        let mut peak = 0f32;
        let mut lost = false;
        if let Some(t) = &self.tap {
            unsafe {
                loop {
                    match t.cap.GetNextPacketSize() {
                        Ok(0) => break,
                        Err(_) => {
                            lost = true;
                            break;
                        }
                        _ => {}
                    }
                    let (mut p, mut n, mut flags) = (std::ptr::null_mut(), 0, 0);
                    if t.cap.GetBuffer(&mut p, &mut n, &mut flags, None, None).is_err() {
                        lost = true;
                        break;
                    }
                    if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 {
                        for f in std::slice::from_raw_parts(p as *const f32, n as usize * t.ch).chunks_exact(t.ch) {
                            let v = f.iter().sum::<f32>() / t.ch as f32;
                            peak = peak.max(v.abs());
                            self.ring[self.pos] = v;
                            self.pos = (self.pos + 1) % N;
                        }
                    }
                    let _ = t.cap.ReleaseBuffer(n);
                }
            }
        }
        if lost {
            self.stop();
        }
        // Hold briefly so a gap between packets does not read as silence.
        self.heard = if peak > 0.0005 { 6 } else { self.heard.saturating_sub(1) };
        let settled = self.bars.iter().all(|b| *b < 0.01);
        if self.heard == 0 && settled {
            self.bars.fill(0.);
            return false;
        }
        if self.heard > 0 {
            self.analyze();
        } else {
            self.bars.iter_mut().for_each(|b| *b *= 0.75);
        }
        true
    }

    fn analyze(&mut self) {
        for i in 0..N {
            self.re[i] = self.ring[(self.pos + i) % N] * self.window[i];
            self.im[i] = 0.;
        }
        fft(&mut self.re, &mut self.im);
        let rate = self.tap.as_ref().map_or(48000., |t| t.rate);
        let bin = |f: f32| f * N as f32 / rate;
        let n = self.bars.len();
        // Scale to the loudest recent bin, so quiet listening fills the display too.
        let top = (1..N / 2).map(|k| self.re[k].hypot(self.im[k])).fold(0., f32::max);
        self.gain = top.max(self.gain * 0.997).max(0.01);
        for i in 0..n {
            let hz = |k: usize| 45. * (14000f32 / 45.).powf(k as f32 / n as f32);
            let (lo, hi) = (bin(hz(i)), bin(hz(i + 1)));
            let mag = |k: usize| self.re[k].hypot(self.im[k]);
            let m = if hi - lo < 1.5 {
                let k = (lo + hi) / 2.; // low bands are narrower than a bin, so interpolate
                mag(k as usize) * (1. - k.fract()) + mag(k as usize + 1) * k.fract()
            } else {
                (lo as usize..=(hi as usize).min(N / 2 - 1)).map(mag).fold(0., f32::max)
            };
            let db = 20. * (m / self.gain + 1e-7).log10() + 14. * i as f32 / n as f32;
            let v = ((db + 46.) / 46.).clamp(0., 1.);
            let b = &mut self.bars[i];
            *b = if v > *b { *b + (v - *b) * 0.7 } else { *b + (v - *b) * 0.22 };
        }
    }
}

fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let (ws, wc) = (-2. * PI / len as f32).sin_cos();
        for s in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1f32, 0f32);
            for k in 0..len / 2 {
                let (a, b) = (s + k, s + k + len / 2);
                let (tr, ti) = (re[b] * cr - im[b] * ci, re[b] * ci + im[b] * cr);
                (re[b], im[b]) = (re[a] - tr, im[a] - ti);
                re[a] += tr;
                im[a] += ti;
                (cr, ci) = (cr * wc - ci * ws, cr * ws + ci * wc);
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn fft_finds_a_tone() {
        let mut re: Vec<f32> = (0..2048).map(|i| (2. * std::f32::consts::PI * 100. * i as f32 / 2048.).cos()).collect();
        let mut im = vec![0.; 2048];
        super::fft(&mut re, &mut im);
        let mag: Vec<f32> = (0..1024).map(|i| re[i].hypot(im[i])).collect();
        assert!((mag[100] - 1024.).abs() < 2., "{}", mag[100]);
        assert!(mag.iter().enumerate().all(|(i, m)| i == 100 || *m < 2.));
    }
}
