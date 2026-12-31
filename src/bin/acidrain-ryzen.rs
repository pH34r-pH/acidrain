//! The only elevated component. Reads no settings, command line, or commands
//! from the desktop. All executables are under Program Files.
#![windows_subsystem = "windows"]
use std::{
    io::Read,
    mem::{size_of, size_of_val},
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::{
    core::w,
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::{
            Com::CoTaskMemFree,
            Pipes::PeekNamedPipe,
            Registry::*,
            Services::*,
            Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE},
        },
        UI::Shell::{FOLDERID_ProgramFiles, IsUserAnAdmin, SHGetKnownFolderPath, KF_FLAG_DEFAULT},
    },
};

fn desktop() -> bool {
    unsafe {
        if let Ok(h) = OpenMutexW(
            SYNCHRONIZATION_SYNCHRONIZE,
            false,
            w!("Local\\acidrain-turn"),
        ) {
            let _ = CloseHandle(h);
            return true;
        }
    }
    false
}

fn amd() -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).ok()?;
        let root = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        Some(
            PathBuf::from(root?)
                .join(r"AMD\RyzenMasterSDK\AMDRyzenMasterCLI\bin-prebuilt\AMDRyzenMasterCLI.exe"),
        )
    }
}

// The SDK CLI can try to install/start its driver when it is unavailable.
// Wait through boot and maintenance instead. Only query the service manager.
fn driver_status() -> windows::core::Result<&'static str> {
    unsafe {
        let scm = OpenSCManagerW(None, None, SC_MANAGER_ENUMERATE_SERVICE)?;
        let mut drivers =
            vec![ENUM_SERVICE_STATUSW::default(); 256 * 1024 / size_of::<ENUM_SERVICE_STATUSW>()];
        let (mut needed, mut count) = (0, 0);
        let result = EnumServicesStatusW(
            scm,
            SERVICE_KERNEL_DRIVER,
            SERVICE_STATE_ALL,
            Some(drivers.as_mut_ptr()),
            size_of_val(drivers.as_slice()) as u32,
            &mut needed,
            &mut count,
            None,
        );
        let _ = CloseServiceHandle(scm);
        result?;
        let mut status = "Ryzen Master driver missing";
        for service in &drivers[..count as usize] {
            let name = service.lpServiceName.to_string()?;
            if !name.starts_with("AMDRyzenMasterDriver") {
                continue;
            }
            status = match service.ServiceStatus.dwCurrentState {
                SERVICE_RUNNING => return Ok("Running"),
                SERVICE_STOP_PENDING => "Ryzen Master driver stopping",
                SERVICE_START_PENDING => "Ryzen Master driver starting",
                _ => "Ryzen Master driver unavailable",
            };
        }
        Ok(status)
    }
}

// Never wait indefinitely for EOF. A child can exit before the last
// inherited copy of its stdout handle closes.
fn query(path: &Path, action: &'static str) -> Result<String, String> {
    let mut proc = Command::new(path)
        .current_dir(path.parent().ok_or("missing SDK directory")?)
        .args(["-a", action])
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("launch failed ({e})"))?;
    let mut pipe = proc.stdout.take().ok_or("missing SDK output")?;
    let handle = HANDLE(pipe.as_raw_handle());
    let start = Instant::now();
    let mut bytes = Vec::new();
    let mut buf = [0; 8192];
    loop {
        if start.elapsed() >= Duration::from_secs(5) || bytes.len() >= 512 * 1024 {
            let _ = proc.kill();
            return Err("SDK timeout or excess output".into());
        }
        let done = proc.try_wait().map_err(|e| e.to_string())?;
        let mut available = 0;
        if unsafe { PeekNamedPipe(handle, None, 0, None, Some(&mut available), None) }.is_ok()
            && available > 0
        {
            let count = buf.len().min(available as usize);
            let n = pipe.read(&mut buf[..count]).map_err(|e| e.to_string())?;
            bytes.extend_from_slice(&buf[..n]);
            continue;
        }
        if let Some(exit) = done {
            let report = String::from_utf8_lossy(&bytes).replace('\0', "");
            if report.contains("Platform init failed") {
                return Err("AMD platform initialization failed".into());
            }
            if report.trim().is_empty() {
                return Err(format!("empty response ({exit})"));
            }
            return Ok(report);
        }
        thread::sleep(Duration::from_millis(40));
    }
}

fn value(report: &str, label: &str, unit: &str) -> Option<f64> {
    report.lines().find_map(|line| {
        let part = if label.is_empty() {
            line
        } else {
            line.split_once(label)?.1
        };
        let first = part.split_once(unit)?.0.split_whitespace().last()?;
        first
            .replace(',', ".")
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.)
    })
}

fn readings(
    mut get: impl FnMut(&'static str) -> Result<String, String>,
) -> Result<(f64, f64), String> {
    let table = get("GetPMTableData");
    let report = table.as_deref().unwrap_or("");
    let watts = value(report, "PPT Current Value", " W").unwrap_or(-1.);
    let valid = |t: &f64| (1.0..=130.).contains(t);
    if let Some(temp) = value(report, "GetCurrentTemperature", " Celsius").filter(valid) {
        return Ok((temp, watts));
    }
    // A missing, malformed or timed-out PM table must not disable temperature.
    let direct = get("GetCurrentTemperature").and_then(|reply| {
        value(&reply, "", " Celsius")
            .filter(valid)
            .ok_or_else(|| "no valid temperature".into())
    });
    direct.map(|t| (t, watts)).map_err(|error| {
        format!(
            "PM table: {}. Direct: {error}",
            table.err().as_deref().unwrap_or("no valid temperature")
        )
    })
}

// Only short reader states are published, never SDK output or user data.
fn status(message: &str) {
    let text: Vec<_> = message.encode_utf16().chain([0]).collect();
    unsafe {
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            w!("Software\\AcidRain"),
            w!("RyzenStatus"),
            REG_SZ.0,
            Some(text.as_ptr().cast()),
            (text.len() * 2) as u32,
        );
    }
}

fn publish(sample: Option<[f64; 3]>) -> bool {
    unsafe {
        let key = w!("Software\\AcidRain");
        let name = w!("Ryzen");
        if let Some(data) = sample {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key,
                name,
                REG_BINARY.0,
                Some(data.as_ptr().cast()),
                24,
            )
            .is_ok()
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, key, name);
            true
        }
    }
}
fn main() {
    if !unsafe { IsUserAnAdmin() }.as_bool() {
        std::process::exit(5)
    }
    let Some(path) = amd() else {
        std::process::exit(2)
    };
    let mut errors = 0u32;
    let mut previous = String::new();
    loop {
        let (state, seconds) = if !desktop() {
            if previous != "Waiting for desktop" {
                publish(None);
            }
            errors = 0;
            ("Waiting for desktop".into(), 5)
        } else {
            let result = match driver_status() {
                Ok("Running") => readings(|action| query(&path, action)),
                Ok(state) => Err(state.to_owned()),
                Err(_) => Err("Cannot query Ryzen Master driver state".into()),
            };
            match result {
                Ok((temp, watts)) => {
                    errors = 0;
                    let at = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs_f64();
                    let message = if !publish(Some([at, temp, watts])) {
                        "Cannot publish sample"
                    } else if watts > 0. {
                        "Active"
                    } else {
                        "Temperature only"
                    };
                    (message.into(), 5)
                }
                Err(reason) => {
                    // Keep the original timestamp. The desktop independently
                    // expires it at 15s even if this helper is stopped.
                    errors = errors.saturating_add(1);
                    (reason, if errors < 4 { 1 } else { 10 })
                }
            }
        };
        if state != previous {
            status(&state);
            previous = state;
        }
        thread::sleep(Duration::from_secs(seconds));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_driver_status_is_readable_without_elevation() {
        assert!(driver_status().is_ok());
    }
    #[test]
    fn direct_temperature_survives_a_failed_table() {
        let t = readings(|action| match action {
            "GetPMTableData" => Err("timeout".into()),
            "GetCurrentTemperature" => Ok("58.75 Celsius".into()),
            _ => unreachable!(),
        });
        assert_eq!(t, Ok((58.75, -1.)));
        assert!(readings(|_| Ok("200 Celsius".into())).is_err());
        assert!(readings(|_| Err("unavailable".into())).is_err());
    }
    #[test]
    fn direct_temperature_preserves_valid_power() {
        let t = readings(|action| {
            Ok(if action == "GetPMTableData" {
                "PPT Current Value : 60.2 W\nGetCurrentTemperature -1 Celsius"
            } else {
                "45 Celsius"
            }
            .into())
        });
        assert_eq!(t, Ok((45., 60.2)));
    }
    #[test]
    fn only_current_values() {
        let report="PPT Current Limit : 200.000000 W\nPPT Current Value : 42.935200 W\nGetCurrentTemperature ........... 58,25 Celsius\n";
        assert_eq!(value(report, "PPT Current Value", " W"), Some(42.9352));
        assert_eq!(
            value(report, "GetCurrentTemperature", " Celsius"),
            Some(58.25)
        );
        assert_eq!(
            value("GetCurrentTemperature ... -1.00 Celsius", "", " Celsius"),
            None
        );
        assert_eq!(
            value("PPT Current Limit : 200 W", "PPT Current Value", " W"),
            None
        );
    }
}
