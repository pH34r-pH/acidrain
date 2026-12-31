//! Local Docker Engine only. Request a single stats report without streaming.
//! HTTP/1.0 keeps responses close-delimited and avoids a chunked decoder.
use super::{Status, Usage};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs::OpenOptions,
    io::{Read, Write},
    os::windows::fs::OpenOptionsExt,
    time::Instant,
};

pub type Counters = HashMap<String, Sample>;
pub struct Sample {
    at: Instant,
    cpu: u64,
    io: Option<u64>,
}

pub fn read(name: &str, previous: &Counters, next: &mut Counters, threads: usize) -> Status {
    response(name)
        .and_then(|data| decode(&data, previous, next, threads))
        .unwrap_or(Status::Unknown)
}

fn response(name: &str) -> Option<Vec<u8>> {
    if name.is_empty()
        || !name.starts_with(|c: char| c.is_ascii_alphanumeric())
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
    {
        return None;
    }
    let mut pipe = OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(0x10000)
        .open(r"\\.\pipe\docker_engine")
        .ok()?;
    write!(pipe,"GET /containers/{name}/stats?stream=false&one-shot=true HTTP/1.0\r\nHost: localhost\r\nConnection: close\r\n\r\n").ok()?;
    let mut data = Vec::new();
    let mut block = [0u8; 8192];
    while data.len() < 1024 * 1024 {
        match pipe.read(&mut block) {
            Ok(0) => break,
            Ok(n) => data.extend_from_slice(&block[..n]),
            Err(e) if e.raw_os_error() == Some(109) => break,
            Err(_) => return None,
        }
    }
    Some(data)
}

fn decode(data: &[u8], previous: &Counters, next: &mut Counters, threads: usize) -> Option<Status> {
    let split = data.windows(4).position(|w| w == b"\r\n\r\n")?;
    match std::str::from_utf8(&data[..split])
        .ok()?
        .split_whitespace()
        .nth(1)?
    {
        "404" => return Some(Status::Offline),
        "200" => {}
        _ => return None,
    }
    let v: Value = serde_json::from_slice(&data[split + 4..]).ok()?;
    if v["read"].as_str()?.starts_with("0001-") {
        return Some(Status::Offline);
    }
    let id = v["id"].as_str()?;
    let cpu = v["cpu_stats"]["cpu_usage"]["total_usage"].as_u64()?;
    let mem = &v["memory_stats"];
    let ram = mem["usage"]
        .as_u64()?
        .saturating_sub(mem["stats"]["inactive_file"].as_u64().unwrap_or(0));
    let io = v["blkio_stats"]["io_service_bytes_recursive"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter(|e| {
                    e["op"].as_str().is_some_and(|op| {
                        op.eq_ignore_ascii_case("read") || op.eq_ignore_ascii_case("write")
                    })
                })
                .filter_map(|e| e["value"].as_u64())
                .sum::<u64>()
        });
    let at = Instant::now();
    let mut usage = Usage {
        ram,
        ..Default::default()
    };
    if let Some(old) = previous.get(id) {
        let seconds = at.duration_since(old.at).as_secs_f64();
        if seconds > 0. && cpu >= old.cpu {
            usage.cpu =
                Some(((cpu - old.cpu) as f64 / 1e9 / seconds * 100. / threads as f64) as f32);
            usage.rate = io
                .zip(old.io)
                .and_then(|(a, b)| a.checked_sub(b))
                .map(|bytes| (bytes as f64 / seconds) as f32);
        }
    }
    next.insert(id.into(), Sample { at, cpu, io });
    Some(Status::Live(usage))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguish_offline_from_unavailable_engine() {
        let get = |data: &[u8]| decode(data, &Counters::new(), &mut Counters::new(), 24);
        assert_eq!(
            get(b"HTTP/1.0 404 Not Found\r\n\r\n"),
            Some(Status::Offline)
        );
        assert_eq!(
            get(b"HTTP/1.0 200 OK\r\n\r\n{\"read\":\"0001-01-01T00:00:00Z\"}"),
            Some(Status::Offline)
        );
        assert_eq!(get(b"HTTP/1.0 500 Error\r\n\r\n"), None);
        assert_eq!(get(b"HTTP/1.0 200 OK\r\n\r\n{}"), None);
        assert!(response("../start").is_none());
    }
    #[test]
    fn docker_uses_deltas_and_avoids_double_counting_block_totals() {
        let data=b"HTTP/1.0 200 OK\r\n\r\n{\"id\":\"job\",\"read\":\"2026-12-30\",\"cpu_stats\":{\"cpu_usage\":{\"total_usage\":2000000000}},\"memory_stats\":{\"usage\":512,\"stats\":{\"inactive_file\":12}},\"blkio_stats\":{\"io_service_bytes_recursive\":[{\"op\":\"Read\",\"value\":300},{\"op\":\"write\",\"value\":100},{\"op\":\"total\",\"value\":400}]}}";
        let mut old = Counters::new();
        assert_eq!(
            decode(data, &Counters::new(), &mut old, 4),
            Some(Status::Live(Usage {
                cpu: None,
                ram: 500,
                rate: None
            }))
        );
        assert_eq!(old["job"].io, Some(400));
        let previous = old.get_mut("job").unwrap();
        previous.at -= std::time::Duration::from_secs(2);
        previous.cpu = 0;
        previous.io = Some(0);
        let Some(Status::Live(u)) = decode(data, &old, &mut Counters::new(), 4) else {
            panic!()
        };
        assert!((u.cpu.unwrap() - 25.).abs() < 0.5);
        assert!((u.rate.unwrap() - 200.).abs() < 4.);
    }
}
