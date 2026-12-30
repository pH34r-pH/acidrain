//! Optional sensors. Only the Kraken status request is sent to USB.
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::System::Registry::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cooler {
    pub liquid: f32,
    pub rpm: u16,
}

fn decode(b: &[u8]) -> Option<Cooler> {
    if b.len() < 19 || b[..2] != [0x75, 1] || !(1..=99).contains(&b[15]) || b[16] > 9 {
        return None;
    }
    Some(Cooler {
        liquid: b[15] as f32 + b[16] as f32 / 10.,
        rpm: u16::from_le_bytes([b[17], b[18]]),
    })
}

fn status(d: &hidapi::HidDevice) -> Option<Cooler> {
    let mut request = [0; 64];
    request[..2].copy_from_slice(&[0x74, 1]);
    // The Windows backend can return Ok(0) on synchronous success.
    d.write(&request).ok()?;
    let mut buf = [0; 64];
    for _ in 0..5 {
        let n = d.read_timeout(&mut buf, 250).ok()?;
        if n == 0 {
            break;
        }
        if let Some(c) = decode(&buf[..n]) {
            return Some(c);
        }
    }
    None
}

#[derive(Default)]
pub struct Kraken(Arc<Mutex<Option<(Instant, Cooler)>>>);
impl Kraken {
    pub fn start() -> Self {
        let state = Self::default();
        let weak = Arc::downgrade(&state.0);
        let _ = std::thread::Builder::new()
            .name("kraken".into())
            .spawn(move || {
                let mut device = None;
                while weak.strong_count() != 0 {
                    if device.is_none() {
                        device = hidapi::HidApi::new()
                            .ok()
                            .and_then(|api| api.open(0x1e71, 0x300e).ok());
                    }
                    let sample = device.as_ref().and_then(status);
                    let Some(slot) = weak.upgrade() else { break };
                    *slot.lock().unwrap() = sample.map(|v| (Instant::now(), v));
                    drop(slot);
                    if sample.is_none() {
                        device = None
                    }
                    std::thread::sleep(Duration::from_secs(if device.is_some() { 3 } else { 30 }));
                }
            });
        state
    }
    pub fn read(&self) -> Option<Cooler> {
        self.0
            .lock()
            .ok()?
            .filter(|(t, _)| t.elapsed() < Duration::from_secs(10))
            .map(|(_, c)| c)
    }
}

// The opt-in helper publishes just timestamp, CPU degrees and package watts.
// Treat the values as untrusted and stop using them when the helper stops.
fn validate([at, temp, ppt]: [f64; 3], now: f64) -> Option<(f32, Option<f32>)> {
    if !(0.0..=15.).contains(&(now - at)) || !(1.0..=130.).contains(&temp) {
        return None;
    }
    Some((
        temp as f32,
        (0.1..=2000.).contains(&ppt).then_some(ppt as f32),
    ))
}

pub fn ryzen() -> Option<(f32, Option<f32>)> {
    let mut data = [0f64; 3];
    let mut len = 24;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\AcidRain"),
            w!("Ryzen"),
            RRF_RT_REG_BINARY,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut len),
        )
        .ok()
        .ok()?;
    }
    if len != 24 {
        return None;
    }
    validate(data, crate::cfg::now())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_status_reports() {
        let mut b = [0; 64];
        b[..2].copy_from_slice(&[0x75, 1]);
        b[15..19].copy_from_slice(&[32, 4, 40, 5]);
        assert_eq!(
            decode(&b),
            Some(Cooler {
                liquid: 32.4,
                rpm: 1320
            })
        );
        assert_eq!(decode(&b[..18]), None);
        b[0] = 0x74;
        assert_eq!(decode(&b), None);
    }
    #[test]
    fn stale_or_invalid_cpu_is_unavailable() {
        assert_eq!(validate([10., 58., 50.], 12.), Some((58., Some(50.))));
        assert_eq!(validate([10., 58., -1.], 12.), Some((58., None)));
        assert_eq!(validate([10., 58., 50.], 26.), None);
        assert_eq!(validate([10., f64::NAN, 50.], 12.), None);
    }
}
