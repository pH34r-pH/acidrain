//! Desktop metrics. Optional vendor sensor bridges live in hardware.
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use crate::services::{Monitor, Process, Service, Listeners};
use windows::core::*;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::SystemInformation::*;

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: u32, buf: *mut c_void, len: u32, ret: *mut u32) -> i32;
}

pub const HIST: usize = 60;
pub type Hist = VecDeque<f32>;
fn push(h: &mut Hist, v: f32) {
    if h.len() == HIST {
        h.pop_front();
    }
    h.push_back(v);
}

#[derive(Default, Clone)]
pub struct Gpu {
    pub name: String,
    pub util: u32,
    pub unavailable: bool,
    pub temp: u32,
    pub watts: Option<f32>,
    pub fan: Option<u32>,
    pub used: f32,
    pub total: f32,
    pub hist: Hist,
}
pub struct Disk {
    pub name: String,
    pub free: f32,
    pub pct: f32,
}

#[derive(Default)]
pub struct Stats {
    pub cpu: f32,
    pub threads: Vec<f32>,
    pub cpu_hist: Hist,
    pub mem_total: f32,
    pub mem_free: f32,
    pub compressed: f32,
    pub top_mem: Vec<(String, f32)>,
    pub top_cpu: Vec<(String, f32)>,
    /// Discrete boards have independent power and fan sensors.
    pub gpus: Vec<Gpu>,
    pub radeon: Option<crate::radeon::Sample>,
    integrated: crate::radeon::Reader,
    pub rx: f32,
    pub tx: f32,
    pub rx_hist: Hist,
    pub disks: Vec<Disk>,
    pub time: String,
    pub date: String,
    pub uptime: String,
    pub energy: crate::energy::Meter,
    pub cooler: Option<crate::hardware::Cooler>,
    pub cpu_watts: Option<f32>,
    /// Zero means no fresh package sensor. Never substitute adapter telemetry.
    pub cpu_temp: f32,
    pub disk_read: f32,
    pub disk_write: f32,
    /// page faults per second
    pub faults: f32,
    pub running: std::collections::HashSet<String>,
    sensors: Sensors,
    /// Live connections to each nation, judged by the program that holds them
    pub links: HashMap<&'static str, u32>,
    friends: HashMap<u32, &'static str>,
    ticks: u64,
    last_ms: u64,
    last_proc_ms: u64,
    cores: Vec<[i64; 2]>,
    procs: HashMap<u32, Process>,
    pub services: Monitor,
    net: (u32, u64, u64),
    buf: Vec<u64>,
    nvml: Option<Nvml>,
}

const GB: f32 = 1073741824.;

impl Stats {
    pub fn new() -> Stats {
        Stats { nvml: Nvml::load(), sensors: Sensors::open(), ..Default::default() }
    }

    /// Call about once a second. Slower-moving sources are read less often.
    pub fn tick(&mut self, services: &[Service]) {
        let now = unsafe { GetTickCount64() };
        self.clock(now);
        self.cpu();
        self.memory();
        self.network(now);
        self.sensors(now);
        self.services.poll(services);
        if self.ticks % 3 == 0 {
            let valid = self.processes(now);
            let listeners = self.connections(!services.is_empty());
            if valid {
                self.services.sample(services, &self.procs, listeners, self.threads.len().max(1));
            } else {
                self.services.rows.clear();
            }
        }
        if self.ticks % 2 == 0 {
            self.radeon = self.integrated.sample();
            if let Some(n) = &self.nvml {
                n.read(&mut self.gpus);
            }
        }
        if self.ticks % 15 == 0 {
            self.disks();
        }
        self.ticks += 1;
        self.last_ms = now;
    }

    fn clock(&mut self, now: u64) {
        let t = unsafe { GetLocalTime() };
        let day = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][t.wDayOfWeek as usize % 7];
        let mon = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(t.wMonth as usize + 11) % 12];
        self.time = format!("{:02}:{:02}", t.wHour, t.wMinute);
        self.date = format!("{day} {} {mon}", t.wDay);
        let h = now / 3_600_000;
        self.uptime = format!("up {}d {}h", h / 24, h % 24);
    }

    fn cpu(&mut self) {
        let mut raw = [[0i64; 6]; 256]; // idle, kernel (includes idle), user, dpc, interrupt, count
        let mut got = 0;
        if unsafe { NtQuerySystemInformation(8, raw.as_mut_ptr() as _, size_of_val(&raw) as u32, &mut got) } != 0 {
            return;
        }
        let n = got as usize / 48;
        self.cores.resize(n, [0; 2]);
        self.threads.resize(n, 0.);
        let (mut busy, mut all) = (0, 0);
        for i in 0..n {
            let (idle, total) = (raw[i][0], raw[i][1] + raw[i][2]);
            let (di, dt) = (idle - self.cores[i][0], total - self.cores[i][1]);
            if self.cores[i][1] != 0 && dt > 0 {
                self.threads[i] = (1. - di as f32 / dt as f32).clamp(0., 1.);
                busy += dt - di;
                all += dt;
            }
            self.cores[i] = [idle, total];
        }
        if all > 0 {
            self.cpu = 100. * busy as f32 / all as f32;
            push(&mut self.cpu_hist, self.cpu / 100.);
        }
    }

    fn memory(&mut self) {
        let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() {
            self.mem_total = m.ullTotalPhys as f32 / GB;
            self.mem_free = m.ullAvailPhys as f32 / GB;
        }
    }

    fn processes(&mut self, now: u64) -> bool {
        let mut got = 0u32;
        self.buf.resize(self.buf.len().max(1 << 16), 0);
        loop {
            let len = self.buf.len() * 8;
            let st = unsafe { NtQuerySystemInformation(5, self.buf.as_mut_ptr() as _, len as u32, &mut got) };
            if st == 0 {
                break;
            }
            if st as u32 != 0xC0000004 || len > 64 << 20 {
                return false;
            }
            self.buf.resize(got as usize / 8 + 8192, 0);
        }
        let mut seen = HashMap::with_capacity(self.procs.len() + 16);
        let mut by: HashMap<String, (f32, f32)> = HashMap::new();
        self.running.clear();
        self.friends.clear();
        self.compressed = 0.;
        let budget = now.saturating_sub(self.last_proc_ms) as f32 * 10_000. * self.threads.len().max(1) as f32;
        let mut p = self.buf.as_ptr() as *const u8;
        // Offsets are the documented-by-use x64 SYSTEM_PROCESS_INFORMATION layout.
        unsafe {
            loop {
                let u = |o: usize| (p.add(o) as *const u64).read_unaligned();
                let pid = u(80) as u32;
                if pid != 0 {
                    let len = (p.add(56) as *const u16).read_unaligned() as usize / 2;
                    let s = String::from_utf16_lossy(std::slice::from_raw_parts(u(64) as *const u16, len));
                    let name = s.strip_suffix(".exe").unwrap_or(&s).to_string();
                    let cpu = u(40) + u(48);
                    let started = u(32);
                    let old = self.procs.get(&pid).filter(|p| p.started == started);
                    let used = old.map(|p| cpu.saturating_sub(p.cpu_ticks));
                    let bytes = if name.starts_with("vmmem") || name == "Memory Compression" { u(144) } else { u(8) };
                    let ws = bytes as f32 / GB;
                    // ReadTransferCount + WriteTransferCount include non-disk I/O.
                    let io = u(232).saturating_add(u(240));
                    let seconds = now.saturating_sub(self.last_proc_ms).max(1) as f32 / 1000.;
                    seen.insert(pid, Process {
                        name: name.clone(), parent: u(88) as u32, started, cpu_ticks: cpu, io,
                        ram: bytes, cpu: used.map(|t| 100. * t as f32 / budget.max(1.)),
                        rate: old.map(|p| io.saturating_sub(p.io) as f32 / seconds),
                    });
                    if let Some(n) = friend(&name) {
                        self.friends.insert(pid, n);
                    }
                    if !self.running.contains(&name) {
                        self.running.insert(name.clone());
                    }
                    if name == "Memory Compression" {
                        self.compressed = ws;
                    }
                    let e = by.entry(name).or_default();
                    e.0 += ws;
                    e.1 += used.unwrap_or_default() as f32;
                }
                match (p as *const u32).read_unaligned() {
                    0 => break,
                    n => p = p.add(n as usize),
                }
            }
        }
        let first = self.last_proc_ms == 0;
        self.procs = seen;
        self.last_proc_ms = now;
        let mut v: Vec<_> = by.into_iter().collect();
        v.sort_by(|a, b| b.1 .0.total_cmp(&a.1 .0));
        self.top_mem = v.iter().take(5).map(|(n, x)| (n.clone(), x.0)).collect();
        v.sort_by(|a, b| b.1 .1.total_cmp(&a.1 .1));
        self.top_cpu = v.iter().take(5).map(|(n, x)| (n.clone(), if first { 0. } else { 100. * x.1 / budget })).collect();
        true
    }

    /// Counts established TCP connections that leave this network. Only the owning program is looked at.
    fn connections(&mut self, watch: bool) -> Listeners {
        self.links.clear();
        let mut listeners = Listeners::default();
        let table = if watch { TCP_TABLE_OWNER_PID_ALL } else { TCP_TABLE_OWNER_PID_CONNECTIONS };
        for (af, row, remote, state, pid) in [(2u32, 24usize, 12usize, 0usize, 20usize), (23, 56, 24, 48, 52)] {
            unsafe {
                let mut len = 0;
                GetExtendedTcpTable(None, &mut len, false, af, table, 0);
                let mut b = vec![0u8; len as usize + 4096];
                len = b.len() as u32;
                if GetExtendedTcpTable(Some(b.as_mut_ptr() as _), &mut len, false, af, table, 0) != 0 {
                    listeners.incomplete = true;
                    continue;
                }
                let u = |r: &[u8], o: usize| u32::from_le_bytes([r[o], r[o + 1], r[o + 2], r[o + 3]]);
                for r in b[4..].chunks_exact(row).take(u(&b, 0) as usize) {
                    if u(r, state) == 2 {
                        let offset = if af == 2 { 8 } else { 20 };
                        let port = u16::from_be_bytes([r[offset], r[offset + 1]]);
                        listeners.ports.entry(port).or_default().push(u(r, pid));
                        continue;
                    }
                    let a = &r[remote..];
                    let near = if af == 2 { a[0] == 127 || a[0] == 10 || (a[0] == 192 && a[1] == 168) || (a[0] == 100 && a[1] & 0xC0 == 64) } else { a[..15].iter().all(|x| *x == 0) || a[0] & 0xFE == 0xFC || a[0] == 0xFE };
                    if u(r, state) == 5 && !near {
                        if let Some(n) = self.friends.get(&u(r, pid)) {
                            *self.links.entry(*n).or_insert(0) += 1;
                        }
                    }
                }
            }
        }
        listeners
    }

    fn network(&mut self, now: u64) {
        unsafe {
            if self.ticks % 10 == 0 {
                let mut i = 0;
                if GetBestInterface(0x08080808, &mut i) == 0 && i != self.net.0 {
                    self.net = (i, 0, 0); // local route lookup, sends nothing
                }
            }
            let mut row = MIB_IF_ROW2 { InterfaceIndex: self.net.0, ..Default::default() };
            if self.net.0 == 0 || GetIfEntry2(&mut row).is_err() {
                return;
            }
            let secs = now.saturating_sub(self.last_ms).max(1) as f32 / 1000.;
            if self.net.1 != 0 {
                self.rx = row.InOctets.saturating_sub(self.net.1) as f32 / secs;
                self.tx = row.OutOctets.saturating_sub(self.net.2) as f32 / secs;
                push(&mut self.rx_hist, self.rx);
            }
            self.net = (self.net.0, row.InOctets, row.OutOctets);
        }
    }

    fn sensors(&mut self, now: u64) {
        let secs = now.saturating_sub(self.last_ms).max(1) as f32 / 1000.;
        let mut io = [0i64; 2];
        for d in &self.sensors.disks {
            let (mut b, mut n) = ([0i64; 11], 0);
            // IOCTL_DISK_PERFORMANCE: bytes read, bytes written, ...
            if unsafe { DeviceIoControl(*d, 0x70020, None, 0, Some(b.as_mut_ptr() as _), 88, Some(&mut n), None) }.is_ok() {
                io[0] += b[0];
                io[1] += b[1];
            }
        }
        let mut perf = [0u32; 256];
        let mut got = 0;
        unsafe { NtQuerySystemInformation(2, perf.as_mut_ptr() as _, 1024, &mut got) };
        let faults = perf[15];
        let old = self.sensors.last.replace((io, faults));
        if let Some((o, f)) = old {
            self.disk_read = (io[0] - o[0]).max(0) as f32 / secs;
            self.disk_write = (io[1] - o[1]).max(0) as f32 / secs;
            self.faults = faults.wrapping_sub(f) as f32 / secs;
        }
        (self.cpu_temp, self.cpu_watts) = crate::hardware::ryzen().unwrap_or_default();
        self.cooler = self.sensors.kraken.read();
    }

    fn disks(&mut self) {
        self.disks.clear();
        let mask = unsafe { GetLogicalDrives() };
        for i in (0..26).filter(|i| mask >> i & 1 == 1) {
            let name = format!("{}:", (b'A' + i as u8) as char);
            let root = HSTRING::from(format!("{name}\\"));
            let (mut free, mut total) = (0, 0);
            unsafe {
                if GetDriveTypeW(&root) == 3 && GetDiskFreeSpaceExW(&root, None, Some(&mut total), Some(&mut free)).is_ok() && total > 32 << 30 {
                    self.disks.push(Disk { name, free: free as f32 / GB, pct: 1. - free as f32 / total as f32 });
                }
            }
        }
    }

}

/// Programs that mostly talk to one of the powers. Others are left out instead of guessed.
fn friend(name: &str) -> Option<&'static str> {
    Some(match name.to_ascii_lowercase().as_str() {
        "codex" | "chatgpt" => "OpenAI",
        "claude" => "Anthropic",
        "gh" | "onedrive" | "ms-teams" | "outlook" | "olk" => "Microsoft",
        "agy" | "antigravity" | "googledrivefs" => "Alphabet",
        _ => return None,
    })
}

type Dev = *mut c_void;
type ProcAddress = unsafe extern "system" fn() -> isize;
type Utilization = unsafe extern "C" fn(Dev, *mut [u32; 2]) -> i32;
type Memory = unsafe extern "C" fn(Dev, *mut [u64; 3]) -> i32;
type Temperature = unsafe extern "C" fn(Dev, i32, *mut u32) -> i32;
type Power = unsafe extern "C" fn(Dev, *mut u32) -> i32;
struct Nvml {
    devs: Vec<(Dev, String)>,
    util: Utilization,
    mem: Memory,
    temp: Temperature,
    power: Power,
    fan: Option<Power>,
}

impl Nvml {
    fn load() -> Option<Nvml> {
        unsafe {
            let lib = LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let get = |n: PCSTR| GetProcAddress(lib, n);
            let init: unsafe extern "C" fn() -> i32 = std::mem::transmute(get(s!("nvmlInit_v2"))?);
            let count: unsafe extern "C" fn(*mut u32) -> i32 = std::mem::transmute(get(s!("nvmlDeviceGetCount_v2"))?);
            let handle: unsafe extern "C" fn(u32, *mut Dev) -> i32 = std::mem::transmute(get(s!("nvmlDeviceGetHandleByIndex_v2"))?);
            let name: unsafe extern "C" fn(Dev, *mut u8, u32) -> i32 = std::mem::transmute(get(s!("nvmlDeviceGetName"))?);
            let mut n = 0;
            if init() != 0 || count(&mut n) != 0 {
                return None;
            }
            let mut devs = Vec::new();
            for i in 0..n {
                let (mut d, mut b) = (std::ptr::null_mut(), [0u8; 96]);
                if handle(i, &mut d) == 0 {
                    name(d, b.as_mut_ptr(), 96);
                    let s = String::from_utf8_lossy(b.split(|c| *c == 0).next().unwrap_or(&[])).into_owned();
                    devs.push((d, s.replace("NVIDIA ", "").replace("GeForce ", "")));
                }
            }
            Some(Nvml {
                devs,
                util: std::mem::transmute::<ProcAddress, Utilization>(get(s!("nvmlDeviceGetUtilizationRates"))?),
                mem: std::mem::transmute::<ProcAddress, Memory>(get(s!("nvmlDeviceGetMemoryInfo"))?),
                temp: std::mem::transmute::<ProcAddress, Temperature>(get(s!("nvmlDeviceGetTemperature"))?),
                fan: get(s!("nvmlDeviceGetFanSpeed")).map(|f| std::mem::transmute::<ProcAddress, Power>(f)),
                power: std::mem::transmute::<ProcAddress, Power>(get(s!("nvmlDeviceGetPowerUsage"))?),
            })
        }
    }
    fn read(&self, out: &mut Vec<Gpu>) {
        out.resize(self.devs.len(), Gpu::default());
        for ((d, name), g) in self.devs.iter().zip(out) {
            let (mut u, mut m, mut t, mut p) = ([0; 2], [0; 3], 0, 0);
            unsafe {
                g.unavailable = (self.util)(*d, &mut u) != 0;
                (self.mem)(*d, &mut m);
                g.temp = if (self.temp)(*d, 0, &mut t) == 0 { t } else { 0 };
                g.watts = ((self.power)(*d, &mut p) == 0 && p > 0).then_some(p as f32 / 1000.);
                let mut speed = 0;
                g.fan = self.fan.and_then(|read| (read(*d, &mut speed) == 0).then_some(speed));
            }
            g.name.clone_from(name);
            g.util = u[0];
            (g.total, g.used) = (m[0] as f32 / GB, m[2] as f32 / GB);
            if !g.unavailable {
                push(&mut g.hist, u[0] as f32 / 100.);
            }
        }
    }
}

// SystemBootEnvironmentInformation supplies a per-boot GUID independent of wall-clock changes.
pub fn boot_id() -> Option<[u8;16]> {
    let mut b = [0u64;4];
    let mut len = 0;
    let status = unsafe { NtQuerySystemInformation(90, b.as_mut_ptr().cast(), 32, &mut len) };
    (status == 0 && len >= 16).then(|| {
        let mut id = [0;16];
        id[..8].copy_from_slice(&b[0].to_le_bytes());
        id[8..].copy_from_slice(&b[1].to_le_bytes());
        id
    })
}

#[derive(Default)]
struct Sensors {
    kraken: crate::hardware::Kraken,
    disks: Vec<HANDLE>,
    last: Option<([i64; 2], u32)>,
}
impl Sensors {
    fn open() -> Sensors {
        let mut s = Sensors { kraken: crate::hardware::Kraken::start(), ..Default::default() };
        unsafe {
            for i in (0..26).filter(|i| GetLogicalDrives() >> i & 1 == 1) {
                let c = (b'A' + i as u8) as char;
                if GetDriveTypeW(&HSTRING::from(format!("{c}:\\"))) == 3 {
                    if let Ok(h) = CreateFileW(&HSTRING::from(format!("\\\\.\\{c}:")), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) {
                        s.disks.push(h);
                    }
                }
            }
        }
        s
    }
}
