//! Integrated Radeon sensors, independent of both NVML and the CPU helper.
//! DXCore identifies the hardware without opening a rendering device.
use std::time::{Duration, Instant};
use windows::Win32::Graphics::DXCore::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct Sample {
    pub util: Option<u32>,
    pub temp: Option<f32>,
    pub shared_bytes: Option<u64>,
}

#[derive(Default)]
pub struct Reader {
    adapter: Option<IDXCoreAdapter>,
    retry: Option<Instant>,
    previous: Option<(Instant, Vec<u64>)>,
}

// Windows SDK 26100 dxcore_interface.h. windows 0.62 projects the interface
// but only the first two state constants. Unsupported queries return None.
const MEMORY: DXCoreAdapterState = DXCoreAdapterState(2);
const ENGINE_US: DXCoreAdapterState = DXCoreAdapterState(4);
const TEMPERATURE: DXCoreAdapterState = DXCoreAdapterState(6);

fn property<const N: usize>(a: &IDXCoreAdapter, key: DXCoreAdapterProperty) -> Option<[u8; N]> {
    let mut data = [0u8; N];
    unsafe { a.GetProperty(key, N, data.as_mut_ptr().cast()).ok()? };
    Some(data)
}

fn discover() -> Option<IDXCoreAdapter> {
    unsafe {
        let factory: IDXCoreAdapterFactory = DXCoreCreateAdapterFactory().ok()?;
        let list: IDXCoreAdapterList = factory
            .CreateAdapterList(&[DXCORE_ADAPTER_ATTRIBUTE_D3D11_GRAPHICS])
            .ok()?;
        (0..list.GetAdapterCount())
            .filter_map(|i| list.GetAdapter::<IDXCoreAdapter>(i).ok())
            .find(|a| {
                let mut id = DXCoreHardwareID::default();
                a.GetProperty(HardwareID, size_of_val(&id), (&raw mut id).cast())
                    .is_ok()
                    && id.vendorID == 0x1002
                    && property(a, IsHardware) == Some([1])
                    && property(a, IsIntegrated) == Some([1])
            })
    }
}

// Input and output use only the integer and float layouts from the SDK.
fn query<const N: usize>(
    a: &IDXCoreAdapter,
    state: DXCoreAdapterState,
    input: &[u32],
) -> Option<[u64; N]> {
    let mut out = [0u64; N];
    unsafe {
        a.QueryState(
            state,
            size_of_val(input),
            Some(input.as_ptr().cast()),
            size_of_val(&out),
            out.as_mut_ptr().cast(),
        )
        .ok()?;
    }
    Some(out)
}

fn busiest(before: &[u64], after: &[u64], elapsed: Duration) -> Option<u32> {
    if before.len() != after.len() || elapsed.as_micros() == 0 {
        return None;
    }
    let mut max = 0;
    for (&a, &b) in before.iter().zip(after) {
        max = max.max(b.checked_sub(a)?);
    }
    (!after.is_empty()).then(|| {
        (100. * max as f64 / elapsed.as_micros() as f64)
            .round()
            .min(100.) as u32
    })
}

impl Reader {
    pub fn sample(&mut self) -> Option<Sample> {
        let now = Instant::now();
        if self
            .adapter
            .as_ref()
            .is_some_and(|a| !unsafe { a.IsValid() })
        {
            *self = Self::default();
        }
        if self.adapter.is_none() {
            if self.retry.is_some_and(|next| now < next) {
                return None;
            }
            self.retry = Some(now + Duration::from_secs(60));
            self.adapter = discover();
        }
        let a = self.adapter.as_ref()?;
        // Physical adapter 0. Engine indices are contiguous. Stop at the first
        // unsupported index and bound the work even for a faulty driver.
        let times: Vec<_> = (0..64)
            .map_while(|engine| {
                // DXCoreEngineQueryInput { physical, engine, process (unused) }
                query::<1>(a, ENGINE_US, &[0, engine, 0]).map(|v| v[0])
            })
            .collect();
        let util = self
            .previous
            .as_ref()
            .and_then(|(at, prev)| busiest(prev, &times, now.duration_since(*at)));
        self.previous = Some((now, times));
        // DXCoreMemoryUsage { committed, resident } for DXCoreMemoryType::Shared.
        let shared_bytes = query::<2>(a, MEMORY, &[0, 1]).map(|usage| usage[1]);
        let temp = query::<1>(a, TEMPERATURE, &[0])
            .map(|v| f32::from_bits(v[0] as u32))
            .filter(|t| (1.0..=130.).contains(t));
        Some(Sample {
            util,
            temp,
            shared_bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn busiest_engine_distinguishes_idle_from_missing_and_resets() {
        let second = Duration::from_secs(1);
        assert_eq!(busiest(&[5, 0], &[400005, 700000], second), Some(70));
        assert_eq!(busiest(&[0], &[0], second), Some(0));
        assert_eq!(busiest(&[0], &[1005000], second), Some(100));
        assert_eq!(busiest(&[1], &[0], second), None);
        assert_eq!(busiest(&[], &[], second), None);
        assert_eq!(busiest(&[0], &[0, 0], second), None);
        assert_eq!(busiest(&[1], &[1], Duration::ZERO), None);
    }

    #[test]
    #[ignore = "requires a live integrated Radeon and Windows DXCore sensor support"]
    fn live_radeon() {
        let mut reader = Reader::default();
        let first = reader.sample().unwrap();
        assert!(first.util.is_none());
        std::thread::sleep(Duration::from_secs(1));
        let second = reader.sample().unwrap();
        println!("{first:?} -> {second:?}");
        assert!(second.util.is_some() && second.temp.is_some() && second.shared_bytes.is_some());
    }
}
