//! Metrics, read straight from the kernel and NVML. No WMI, no performance counters, no child processes.
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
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
    pub watts: u32,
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
    pub gpus: Vec<Gpu>,
    pub rx: f32,
    pub tx: f32,
    pub rx_hist: Hist,
    pub disks: Vec<Disk>,
    pub time: String,
    pub date: String,
    pub uptime: String,
    /// Radeon graphics share the Ryzen package, so its sensor stands in for the CPU's.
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
    procs: HashMap<usize, i64>,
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
    pub fn tick(&mut self) {
        let now = unsafe { GetTickCount64() };
        self.clock(now);
        self.cpu();
        self.memory();
        self.network(now);
        self.sensors(now);
        if self.ticks % 3 == 0 {
            self.processes(now);
            self.connections();
        }
        if self.ticks % 2 == 0 {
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

    fn processes(&mut self, now: u64) {
        let mut got = 0u32;
        self.buf.resize(self.buf.len().max(1 << 16), 0);
        loop {
            let len = self.buf.len() * 8;
            let st = unsafe { NtQuerySystemInformation(5, self.buf.as_mut_ptr() as _, len as u32, &mut got) };
            if st == 0 {
                break;
            }
            if st as u32 != 0xC0000004 || len > 64 << 20 {
                return;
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
                let pid = u(80) as usize;
                if pid != 0 {
                    let len = (p.add(56) as *const u16).read_unaligned() as usize / 2;
                    let s = String::from_utf16_lossy(std::slice::from_raw_parts(u(64) as *const u16, len));
                    let name = s.strip_suffix(".exe").unwrap_or(&s).to_string();
                    let cpu = (u(40) + u(48)) as i64;
                    let used = self.procs.get(&pid).map_or(0, |old| (cpu - old).max(0));
                    let ws = if name.starts_with("vmmem") || name == "Memory Compression" { u(144) } else { u(8) } as f32 / GB;
                    seen.insert(pid, cpu);
                    if let Some(n) = friend(&name) {
                        self.friends.insert(pid as u32, n);
                    }
                    if !self.running.contains(&name) {
                        self.running.insert(name.clone());
                    }
                    if name == "Memory Compression" {
                        self.compressed = ws;
                    }
                    let e = by.entry(name).or_default();
                    e.0 += ws;
                    e.1 += used as f32;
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
    }

    /// Counts established TCP connections that leave this network. Only the owning program is looked at.
    fn connections(&mut self) {
        self.links.clear();
        for (af, row, remote, state, pid) in [(2u32, 24usize, 12usize, 0usize, 20usize), (23, 56, 24, 48, 52)] {
            unsafe {
                let mut len = 0;
                GetExtendedTcpTable(None, &mut len, false, af, TCP_TABLE_OWNER_PID_CONNECTIONS, 0);
                let mut b = vec![0u8; len as usize + 4096];
                len = b.len() as u32;
                if GetExtendedTcpTable(Some(b.as_mut_ptr() as _), &mut len, false, af, TCP_TABLE_OWNER_PID_CONNECTIONS, 0) != 0 {
                    continue;
                }
                let u = |r: &[u8], o: usize| u32::from_le_bytes([r[o], r[o + 1], r[o + 2], r[o + 3]]);
                for r in b[4..].chunks_exact(row).take(u(&b, 0) as usize) {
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
        if let Some(t) = self.sensors.package_temp() {
            self.cpu_temp = t;
        }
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
                (self.temp)(*d, 0, &mut t);
                (self.power)(*d, &mut p);
            }
            g.name.clone_from(name);
            (g.util, g.temp, g.watts) = (u[0], t, p / 1000);
            (g.total, g.used) = (m[0] as f32 / GB, m[2] as f32 / GB);
            if !g.unavailable {
                push(&mut g.hist, u[0] as f32 / 100.);
            }
        }
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Adapter {
    handle: u32,
    luid: [u32; 2],
    sources: u32,
    precise: i32,
}
#[repr(C)]
struct EnumAdapters {
    n: u32,
    list: *mut Adapter,
}
#[repr(C)]
struct QueryAdapter {
    handle: u32,
    kind: u32,
    data: *mut c_void,
    size: u32,
}
#[link(name = "gdi32")]
extern "system" {
    fn D3DKMTEnumAdapters2(e: *mut EnumAdapters) -> i32;
    fn D3DKMTQueryAdapterInfo(q: *mut QueryAdapter) -> i32;
}

/// The same adapter query Task Manager uses. Needs no driver and no admin rights.
#[derive(Default)]
struct Sensors {
    radeon: Option<u32>,
    disks: Vec<HANDLE>,
    last: Option<([i64; 2], u32)>,
}
impl Sensors {
    fn open() -> Sensors {
        let mut s = Sensors::default();
        let mut list = [Adapter::default(); 16];
        unsafe {
            let mut e = EnumAdapters { n: 16, list: list.as_mut_ptr() };
            if D3DKMTEnumAdapters2(&mut e) == 0 {
                for a in &list[..(e.n as usize).min(16)] {
                    let mut b = [0u16; 1040]; // registry info: the adapter name comes first
                    let mut q = QueryAdapter { handle: a.handle, kind: 8, data: b.as_mut_ptr() as _, size: 2080 };
                    let name = if D3DKMTQueryAdapterInfo(&mut q) == 0 { String::from_utf16_lossy(&b[..60]) } else { String::new() };
                    if name.starts_with("AMD Radeon(TM) Graphics") {
                        s.radeon = Some(a.handle);
                    }
                }
            }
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
    fn package_temp(&self) -> Option<f32> {
        let mut b = [0u32; 16]; // performance data: tenths of a degree at byte 56
        let mut q = QueryAdapter { handle: self.radeon?, kind: 62, data: b.as_mut_ptr() as _, size: 64 };
        (unsafe { D3DKMTQueryAdapterInfo(&mut q) } == 0 && b[14] > 0).then(|| b[14] as f32 / 10.)
    }
}
