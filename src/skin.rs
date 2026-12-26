//! Windows theming through documented settings and calls only. Nothing is patched or injected.
//! The first `apply` saves what was there; `undo` puts it back.
use crate::cfg::{self, Config};
use crate::gfx::{mix, rgb};
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const DWM: &str = "Software\\Microsoft\\Windows\\DWM";
const ACCENT: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent";
const PERSONAL: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
const VALUES: [(&str, &str); 7] = [
    (DWM, "AccentColor"),
    (DWM, "ColorizationColor"),
    (DWM, "ColorizationAfterglow"),
    (ACCENT, "AccentColorMenu"),
    (ACCENT, "StartColorMenu"),
    (ACCENT, "AccentPalette"),
    (PERSONAL, "ColorPrevalence"),
];

fn get(key: &str, name: &str) -> Option<(u32, Vec<u8>)> {
    let (k, n) = (HSTRING::from(key), HSTRING::from(name));
    let (mut kind, mut b, mut len) = (REG_VALUE_TYPE(0), vec![0u8; 256], 256u32);
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, &k, &n, RRF_RT_ANY, Some(&mut kind), Some(b.as_mut_ptr() as _), Some(&mut len)) };
    b.truncate(len as usize);
    r.is_ok().then_some((kind.0, b))
}
fn set(key: &str, name: &str, kind: u32, d: &[u8]) {
    unsafe {
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), kind, Some(d.as_ptr() as _), d.len() as u32);
    }
}
fn announce() {
    unsafe {
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(w!("ImmersiveColorSet").as_ptr() as isize), SMTO_ABORTIFHUNG, 500, None);
    }
}

/// Starts acidrain at sign-in through the ordinary per-user startup list (Settings > Apps > Startup).
pub fn autostart(on: bool) {
    const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    if on {
        let exe = std::env::current_exe().unwrap_or_default();
        let v: Vec<u8> = format!("\"{}\"\0", exe.display()).encode_utf16().flat_map(u16::to_le_bytes).collect();
        set(RUN, "acidrain", 1, &v);
    } else {
        unsafe {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN), w!("acidrain"));
        }
    }
}

fn env(k: &str) -> PathBuf {
    PathBuf::from(std::env::var(k).unwrap_or_default())
}
fn terminal() -> PathBuf {
    env("LOCALAPPDATA").join("Packages/Microsoft.WindowsTerminal_8wekyb3d8bbwe/LocalState/settings.json")
}
fn vscode() -> PathBuf {
    env("APPDATA").join("Code/User/settings.json")
}
fn obs() -> PathBuf {
    env("APPDATA").join("obs-studio/themes/Yami_Acidrain.ovt")
}
fn undo_file() -> PathBuf {
    cfg::dir().join("undo.json")
}

fn hex(c: [f32; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", (c[0] * 255.) as u8, (c[1] * 255.) as u8, (c[2] * 255.) as u8)
}
const BLACK: [f32; 3] = [0.016, 0.016, 0.031];

fn snapshot() {
    if undo_file().exists() {
        return;
    }
    let reg: Vec<Value> = VALUES.iter().map(|(k, n)| json!({"key": k, "name": n, "was": get(k, n)})).collect();
    // For the two settings files, remember only the keys acidrain changes, so later edits of yours survive an undo.
    let read = |p: PathBuf| std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let t = read(terminal()).unwrap_or(json!({}));
    let v = read(vscode());
    let u = json!({
        "registry": reg,
        "terminal": {"defaults": TERM_KEYS.iter().map(|k| (k.to_string(), t["profiles"]["defaults"][k].clone())).collect::<Map<_, _>>(), "theme": t["theme"]},
        "vscode_existed": vscode().exists(),
        "vscode_colors": v.map(|v| v["workbench.colorCustomizations"].clone()),
    });
    let _ = std::fs::write(undo_file(), serde_json::to_vec_pretty(&u).unwrap());
    let b = cfg::dir().join("backup");
    let _ = std::fs::create_dir_all(&b);
    let _ = std::fs::copy(terminal(), b.join("terminal-settings.json"));
    let _ = std::fs::copy(vscode(), b.join("vscode-settings.json"));
}
const TERM_KEYS: [&str; 3] = ["colorScheme", "opacity", "useAcrylic"];

/// Edits a JSON settings file. Files with comments or errors are left untouched.
fn edit(p: PathBuf, create: bool, f: impl FnOnce(&mut Map<String, Value>)) {
    let mut v = match std::fs::read(&p) {
        Ok(b) => match serde_json::from_slice::<Value>(&b) {
            Ok(Value::Object(m)) => m,
            _ => return,
        },
        Err(_) if create && p.parent().is_some_and(|d| d.exists()) => Map::new(),
        Err(_) => return,
    };
    f(&mut v);
    let tmp = p.with_extension("acidrain-tmp");
    if std::fs::write(&tmp, serde_json::to_vec_pretty(&v).unwrap()).is_ok() {
        let _ = std::fs::rename(tmp, p);
    }
}

pub fn apply(c: &Config) {
    snapshot();
    let (p, s, w) = (rgb(Config::color(&c.primary)), rgb(Config::color(&c.secondary)), rgb(Config::color(&c.warning)));
    let shade = |t: f32| mix(BLACK, p, t);
    // Light to dark. Windows paints the taskbar and Start from the dark end, so those stay near black.
    let ramp = [mix(p, [1.; 3], 0.6), mix(p, [1.; 3], 0.4), mix(p, [1.; 3], 0.2), p, shade(0.45), shade(0.12), shade(0.05), s];
    let b = |v: f32| (v * 255.) as u8;
    let pal: Vec<u8> = ramp.iter().flat_map(|c| [b(c[0]), b(c[1]), b(c[2]), 0]).collect();
    let abgr = |c: [f32; 3]| [b(c[0]), b(c[1]), b(c[2]), 255];
    let argb = [b(p[2]), b(p[1]), b(p[0]), 0xC4];
    set(DWM, "AccentColor", 4, &abgr(p));
    set(DWM, "ColorizationColor", 4, &argb);
    set(DWM, "ColorizationAfterglow", 4, &argb);
    set(ACCENT, "AccentColorMenu", 4, &abgr(p));
    set(ACCENT, "StartColorMenu", 4, &abgr(ramp[5]));
    set(ACCENT, "AccentPalette", 3, &pal);
    set(PERSONAL, "ColorPrevalence", 4, &1u32.to_le_bytes());
    announce();

    let ink = "#EEF0F4";
    edit(terminal(), false, |m| {
        let lift = |c: [f32; 3]| hex(mix(c, [1.; 3], 0.35));
        let scheme = json!({
            "name": "acidrain", "background": hex(BLACK), "foreground": ink, "cursorColor": hex(p), "selectionBackground": hex(shade(0.55)),
            "black": "#15151C", "red": "#FF4D5E", "green": "#3FE08F", "yellow": "#FFC247", "blue": "#4DA3FF", "purple": "#C08BFF", "cyan": hex(s), "white": "#C9CDD8",
            "brightBlack": "#7C8294", "brightRed": "#FF8A95", "brightGreen": "#8CF0BE", "brightYellow": "#FFDB8F", "brightBlue": "#93C6FF", "brightPurple": "#DABCFF", "brightCyan": lift(s), "brightWhite": "#FFFFFF"
        });
        let theme = json!({"name": "acidrain", "window": {"applicationTheme": "dark", "useMica": false}, "tabRow": {"background": hex(BLACK) + "FF", "unfocusedBackground": hex(BLACK) + "FF"}, "tab": {"background": hex(shade(0.3)) + "FF", "unfocusedBackground": hex(BLACK) + "FF"}});
        for (k, v) in [("schemes", scheme), ("themes", theme)] {
            let a = m.entry(k).or_insert(json!([]));
            if let Some(a) = a.as_array_mut() {
                a.retain(|x| x["name"] != "acidrain");
                a.push(v);
            }
        }
        m.insert("theme".into(), "acidrain".into());
        let d = m.entry("profiles").or_insert(json!({}));
        if d.is_object() {
            for (k, v) in TERM_KEYS.iter().zip([json!("acidrain"), json!(92), json!(false)]) {
                d["defaults"][k] = v;
            }
        }
    });
    edit(vscode(), true, |m| {
        let (bg, line, sel) = (hex(BLACK), hex(shade(0.35)), hex(shade(0.3)));
        let o = m.entry("workbench.colorCustomizations").or_insert(json!({}));
        for (k, v) in [
            ("editor.background", &bg), ("sideBar.background", &bg), ("activityBar.background", &bg), ("panel.background", &bg), ("terminal.background", &bg),
            ("titleBar.activeBackground", &bg), ("titleBar.inactiveBackground", &bg), ("statusBar.background", &bg), ("editorGroupHeader.tabsBackground", &bg), ("tab.inactiveBackground", &bg),
            ("tab.activeBackground", &sel), ("list.activeSelectionBackground", &sel), ("editorGroup.border", &line), ("sideBar.border", &line), ("panel.border", &line), ("statusBar.border", &line),
            ("tab.activeBorderTop", &hex(p)), ("focusBorder", &hex(p)), ("editorCursor.foreground", &hex(p)), ("activityBarBadge.background", &hex(p)), ("button.background", &hex(p)), ("button.foreground", &"#050507".into()),
            ("textLink.foreground", &hex(s)), ("editorWarning.foreground", &hex(w)),
        ] {
            if o.is_object() {
                o[k] = Value::String(v.clone());
            }
        }
    });
    if obs().parent().and_then(|d| d.parent()).is_some_and(|d| d.exists()) {
        let _ = std::fs::create_dir_all(obs().parent().unwrap());
        let g = |t: f32| hex(mix(BLACK, [1.; 3], t));
        let css = format!(
            "@OBSThemeMeta {{\n    name: 'Acidrain';\n    id: 'com.obsproject.Yami.Acidrain';\n    extends: 'com.obsproject.Yami';\n    author: 'acidrain';\n    dark: 'true';\n}}\n\n@OBSThemeVars {{\n    --grey1: {};\n    --grey2: {};\n    --grey3: {};\n    --grey4: {};\n    --grey5: {};\n    --grey6: {};\n    --grey7: {};\n    --grey8: {};\n    --primary: {};\n    --primary_light: {};\n    --primary_dark: {};\n    --button_bg_red: {};\n}}\n",
            g(0.36), g(0.3), g(0.2), g(0.14), g(0.1), g(0.05), g(0.02), hex(BLACK), hex(shade(0.6)), hex(shade(0.8)), hex(shade(0.35)), hex(shade(0.5))
        );
        let _ = std::fs::write(obs(), css);
    }
}

pub fn undo() {
    let Some(u) = std::fs::read(undo_file()).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return };
    for r in u["registry"].as_array().into_iter().flatten() {
        let (Some(k), Some(n)) = (r["key"].as_str(), r["name"].as_str()) else { continue };
        match serde_json::from_value::<(u32, Vec<u8>)>(r["was"].clone()) {
            Ok((kind, d)) => set(k, n, kind, &d),
            Err(_) => unsafe {
                let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(k), &HSTRING::from(n));
            },
        }
    }
    announce();
    let put = |m: &mut Map<String, Value>, k: &str, v: &Value| {
        if v.is_null() { m.remove(k); } else { m.insert(k.into(), v.clone()); }
    };
    edit(terminal(), false, |m| {
        for k in ["schemes", "themes"] {
            if let Some(a) = m.get_mut(k).and_then(|a| a.as_array_mut()) {
                a.retain(|x| x["name"] != "acidrain");
            }
        }
        put(m, "theme", &u["terminal"]["theme"]);
        if let Some(d) = m.get_mut("profiles").and_then(|p| p["defaults"].as_object_mut()) {
            TERM_KEYS.iter().for_each(|k| put(d, k, &u["terminal"]["defaults"][k]));
        }
    });
    let mut empty = false;
    edit(vscode(), false, |m| {
        put(m, "workbench.colorCustomizations", &u["vscode_colors"]);
        empty = m.is_empty();
    });
    if empty && u["vscode_existed"] == false {
        let _ = std::fs::remove_file(vscode());
    }
    let _ = std::fs::remove_file(obs());
    let _ = std::fs::remove_file(undo_file());
}

// ---- live window styling: lasts until the window closes or acidrain quits ----

fn styleable(h: HWND) -> bool {
    unsafe {
        let (st, ex) = (GetWindowLongW(h, GWL_STYLE) as u32, GetWindowLongW(h, GWL_EXSTYLE) as u32);
        IsWindowVisible(h).as_bool() && st & WS_CAPTION.0 == WS_CAPTION.0 && st & WS_CHILD.0 == 0 && ex & WS_EX_TOOLWINDOW.0 == 0
    }
}
fn attr(h: HWND, a: DWMWINDOWATTRIBUTE, v: u32) {
    unsafe {
        let _ = DwmSetWindowAttribute(h, a, &v as *const _ as _, 4);
    }
}
fn bgr(c: [f32; 3]) -> u32 {
    (c[0] * 255.) as u32 | ((c[1] * 255.) as u32) << 8 | ((c[2] * 255.) as u32) << 16
}
pub fn window(h: HWND, c: &Config, active: bool) {
    if !styleable(h) {
        return;
    }
    let p = rgb(Config::color(&c.primary));
    attr(h, DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
    attr(h, DWMWA_WINDOW_CORNER_PREFERENCE, 1);
    attr(h, DWMWA_BORDER_COLOR, bgr(if active { p } else { mix(BLACK, p, 0.28) }));
    attr(h, DWMWA_CAPTION_COLOR, bgr(mix(BLACK, p, if active { 0.1 } else { 0.02 })));
    attr(h, DWMWA_TEXT_COLOR, bgr(if active { [0.93, 0.94, 0.96] } else { [0.6, 0.62, 0.68] }));
}
pub fn all_windows(c: Option<&Config>) {
    unsafe extern "system" fn cb(h: HWND, v: LPARAM) -> BOOL {
        match (v.0 as *const Config).as_ref() {
            Some(c) => window(h, c, h == GetForegroundWindow()),
            None if styleable(h) => {
                attr(h, DWMWA_WINDOW_CORNER_PREFERENCE, 0);
                for a in [DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR] {
                    attr(h, a, 0xFFFFFFFF); // back to the system default
                }
            }
            None => {}
        }
        true.into()
    }
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(c.map_or(0, |c| c as *const _ as isize)));
    }
}
