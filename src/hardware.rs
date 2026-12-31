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
    wait_for_status(|buf, ms| d.read_timeout(buf, ms).ok())
}

// A Kraken also queues periodic 75 02 reports. Drain past them until we
// receive the requested 75 01 reply, subject to one overall deadline.
fn wait_for_status(mut read: impl FnMut(&mut [u8], i32) -> Option<usize>) -> Option<Cooler> {
    let end = Instant::now() + Duration::from_millis(500);
    let mut buf = [0; 64];
    loop {
        let remaining = end.checked_duration_since(Instant::now())?;
        let n = read(&mut buf, remaining.as_millis().max(1) as i32)?;
        if n == 0 {
            return None;
        }
        if let Some(c) = decode(&buf[..n]) {
            return Some(c);
        }
    }
}

const COOLER_TTL: Duration = Duration::from_secs(10);
type LastReading = Option<(Instant, Cooler)>;

fn update(last: &mut LastReading, sample: Option<Cooler>, now: Instant) -> Duration {
    if let Some(value) = sample {
        *last = Some((now, value));
        return Duration::from_secs(3);
    }
    if last.is_some_and(|(at, _)| now.duration_since(at) < COOLER_TTL) {
        return Duration::from_secs(1);
    }
    *last = None;
    Duration::from_secs(30)
}

#[derive(Default)]
pub struct Kraken(Arc<Mutex<LastReading>>);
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
                    let delay = update(&mut slot.lock().unwrap(), sample, Instant::now());
                    drop(slot);
                    if sample.is_none() {
                        device = None
                    }
                    std::thread::sleep(delay);
                }
            });
        state
    }
    pub fn read(&self) -> Option<Cooler> {
        self.0
            .lock()
            .ok()?
            .filter(|(t, _)| t.elapsed() < COOLER_TTL)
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
    fn queued_periodic_reports_do_not_hide_the_requested_status() {
        let mut calls = 0;
        let result = wait_for_status(|buf, _| {
            calls += 1;
            buf[0] = 0x75;
            buf[1] = if calls == 12 { 1 } else { 2 };
            buf[15..19].copy_from_slice(&[35, 5, 220, 5]);
            Some(64)
        });
        assert_eq!(
            result,
            Some(Cooler {
                liquid: 35.5,
                rpm: 1500
            })
        );
        assert_eq!(wait_for_status(|_, _| Some(0)), None);
    }

    #[test]
    fn brief_misses_retain_the_original_timestamp_and_expire() {
        let now = Instant::now();
        let mut last = None;
        let sample = Cooler {
            liquid: 35.,
            rpm: 0,
        };
        update(&mut last, Some(sample), now);
        assert_eq!(
            update(&mut last, None, now + Duration::from_secs(3)),
            Duration::from_secs(1)
        );
        assert_eq!(last, Some((now, sample)));
        update(&mut last, None, now + COOLER_TTL);
        assert!(last.is_none());
    }

    #[test]
    fn stale_or_invalid_cpu_is_unavailable() {
        assert_eq!(validate([10., 58., 50.], 12.), Some((58., Some(50.))));
        assert_eq!(validate([10., 58., -1.], 12.), Some((58., None)));
        assert_eq!(validate([10., 58., 50.], 26.), None);
        assert_eq!(validate([10., f64::NAN, 50.], 12.), None);
    }
}
