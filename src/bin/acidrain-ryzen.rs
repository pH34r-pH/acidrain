//! The only elevated component. Reads no settings, command line, or commands
//! from the desktop. All executables are under Program Files.
#![windows_subsystem = "windows"]
use std::{
    io::Read,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::{
    core::w,
    Win32::{
        Foundation::CloseHandle,
        System::{
            Com::CoTaskMemFree,
            Registry::*,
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

fn query(path: &Path, action: &'static str) -> Option<String> {
    let mut proc = Command::new(path)
        .current_dir(path.parent()?)
        .args(["-a", action])
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let pipe = proc.stdout.take()?;
    let read = thread::spawn(move || {
        let mut bytes = Vec::new();
        pipe.take(512 * 1024).read_to_end(&mut bytes).ok()?;
        Some(String::from_utf8_lossy(&bytes).replace('\0', ""))
    });
    let start = Instant::now();
    loop {
        match proc.try_wait() {
            Ok(Some(_)) => return read.join().ok()?,
            Ok(None) if start.elapsed() < Duration::from_secs(8) => {
                thread::sleep(Duration::from_millis(50))
            }
            _ => {
                let _ = proc.kill();
                let _ = proc.wait();
                return None;
            }
        }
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

fn measure(path: &Path) -> Option<[f64; 3]> {
    let report = query(path, "GetPMTableData")?;
    let watts = value(&report, "PPT Current Value", " W").unwrap_or(-1.);
    let temp = value(&report, "GetCurrentTemperature", " Celsius")
        .or_else(|| value(&query(path, "GetCurrentTemperature")?, "", " Celsius"))?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs_f64();
    Some([now, temp, watts])
}

fn publish(sample: Option<[f64; 3]>) {
    unsafe {
        let key = w!("Software\\AcidRain");
        let name = w!("Ryzen");
        if let Some(data) = sample {
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key,
                name,
                REG_BINARY.0,
                Some(data.as_ptr().cast()),
                24,
            );
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, key, name);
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
    let mut live = false;
    loop {
        if desktop() {
            let sample = measure(&path);
            publish(sample);
            live = sample.is_some();
            if !live {
                thread::sleep(Duration::from_secs(25));
            }
        } else if live {
            publish(None);
            live = false;
        }
        thread::sleep(Duration::from_secs(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
