//! Windows theming through documented settings and calls only. Nothing is patched or injected.
//! The first `apply` saves what was there; `undo` puts it back.
use crate::cfg::{self, Config};
use crate::gfx::{mix, rgb};
use serde_json::{json, Map, Value};
use std::io;
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const DWM: &str = "Software\\Microsoft\\Windows\\DWM";
const ACCENT: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent";
const PERSONAL: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
const LEGACY_VALUES: [(&str, &str); 7] = [
    (DWM, "AccentColor"),
    (DWM, "ColorizationColor"),
    (DWM, "ColorizationAfterglow"),
    (ACCENT, "AccentColorMenu"),
    (ACCENT, "StartColorMenu"),
    (ACCENT, "AccentPalette"),
    (PERSONAL, "ColorPrevalence"),
];

// The original journal keyed entries by value name. DWM and Personalize
// both use ColorPrevalence, so give the new DWM entry its own journal key.
fn registry_keys() -> impl Iterator<Item=(&'static str,&'static str,&'static str)> {
    LEGACY_VALUES.into_iter().map(|(path,name)|(path,name,name)).chain([
        (DWM,"ColorPrevalence","DwmColorPrevalence"),
        (DWM,"AccentColorInactive","AccentColorInactive"),
        (PERSONAL,"SystemUsesLightTheme","SystemUsesLightTheme"),
        (PERSONAL,"AppsUseLightTheme","AppsUseLightTheme"),
    ])
}

fn get(key: &str, name: &str) -> io::Result<Option<(u32, Vec<u8>)>> {
    let (k, n) = (HSTRING::from(key), HSTRING::from(name));
    let (mut kind, mut b, mut len) = (REG_VALUE_TYPE(0), vec![0u8; 256], 256u32);
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, &k, &n, RRF_RT_ANY, Some(&mut kind), Some(b.as_mut_ptr() as _), Some(&mut len)) };
    b.truncate(len as usize);
    if r == ERROR_FILE_NOT_FOUND || r == ERROR_PATH_NOT_FOUND { return Ok(None); }
    if r.is_err() { return Err(io::Error::from_raw_os_error(r.0 as i32)); }
    Ok(Some((kind.0, b)))
}
fn set(key: &str, name: &str, kind: u32, d: &[u8]) -> io::Result<()> {
    let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), kind, Some(d.as_ptr() as _), d.len() as u32) };
    if r.is_ok() { Ok(()) } else { Err(io::Error::from_raw_os_error(r.0 as i32)) }
}
fn announce() {
    unsafe {
        for section in [w!("ImmersiveColorSet"), w!("WindowsThemeElement")] {
            SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(section.as_ptr() as isize), SMTO_ABORTIFHUNG, 250, None);
        }
        if let Ok(Some((_,bytes))) = get(DWM, "ColorizationColor") {
            if let Ok(data) = <[u8;4]>::try_from(bytes) {
                let _ = SendNotifyMessageW(HWND_BROADCAST, WM_DWMCOLORIZATIONCOLORCHANGED, WPARAM(u32::from_le_bytes(data) as usize), LPARAM(0));
            }
        }
    }
}

/// Starts acidrain at sign-in through the ordinary per-user startup list (Settings > Apps > Startup).
pub fn autostart(on: bool) {
    const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    if on {
        let exe = std::env::current_exe().unwrap_or_default();
        let v: Vec<u8> = format!("\"{}\"\0", exe.display()).encode_utf16().flat_map(u16::to_le_bytes).collect();
        if let Err(e) = set(RUN, "acidrain", 1, &v) { cfg::report(e); }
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

type Fields = Map<String, Value>;
const COLORS: &str = "workbench.colorCustomizations";
const TERM_KEYS: [&str; 3] = ["colorScheme", "opacity", "useAcrylic"];

/// Each entry describes one owned key. Absence in 'before' means delete it.
/// During a palette change either the last or the pending value may be on disk.
#[derive(Default, serde::Serialize, serde::Deserialize, Clone)]
struct Changes {
    before: Fields,
    applied: Fields,
    previous: Fields,
}

impl Changes {
    fn plan(&mut self, current: &Fields, wanted: Option<&Fields>) -> Fields {
        let mut out = current.clone();
        if let Some(wanted) = wanted {
            for (key, value) in wanted {
                let now = current.get(key);
                if let Some(last) = self.applied.get(key) {
                    if now != Some(last) && !(self.previous.contains_key(key) && now == self.previous.get(key)) {
                        continue; // The user edited this key after applying the theme.
                    }
                    if let Some(v) = now {
                        self.previous.insert(key.clone(), v.clone());
                    }
                } else if let Some(v) = now {
                    self.before.insert(key.clone(), v.clone());
                }
                self.applied.insert(key.clone(), value.clone());
                out.insert(key.clone(), value.clone());
            }
        } else {
            for (key, value) in &self.applied {
                let Some(now) = current.get(key) else { continue };
                if now == value || self.previous.get(key) == Some(now) {
                    if let Some(old) = self.before.get(key) {
                        out.insert(key.clone(), old.clone());
                    } else {
                        out.remove(key);
                    }
                }
            }
        }
        out
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Recovery {
    registry: Changes,
    terminal: Changes,
    vscode: Changes,
    obs: Changes,
    vscode_existed: bool,
    had_colors: bool,
}

struct Palette {
    registry: Fields,
    terminal: Fields,
    vscode: Fields,
    obs: Fields,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn registry_values() -> io::Result<Fields> {
    let mut fields = Fields::new();
    for (key, name, id) in registry_keys() {
        if let Some(value) = get(key, name)? {
            fields.insert(id.into(), json!(value));
        }
    }
    Ok(fields)
}

fn write_registry(old: &Fields, updated: &Fields) -> io::Result<()> {
    for (key, name, id) in registry_keys() {
        if old.get(id) == updated.get(id) { continue; }
        if let Some(v) = updated.get(id) {
            let (kind, bytes): (u32, Vec<u8>) = serde_json::from_value(v.clone())?;
            set(key, name, kind, &bytes)?;
        } else {
            let code = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name)) };
            if code.is_err() && code != ERROR_FILE_NOT_FOUND {
                return Err(io::Error::from_raw_os_error(code.0 as i32));
            }
        }
    }
    Ok(())
}

fn terminal_fields(doc: &Value) -> Fields {
    let mut fields = Fields::new();
    if let Some(v) = doc.get("theme") {
        fields.insert("theme".into(), v.clone());
    }
    for key in TERM_KEYS {
        if let Some(v) = doc["profiles"]["defaults"].get(key) {
            fields.insert(key.into(), v.clone());
        }
    }
    for key in ["schemes", "themes"] {
        if let Some(v) = doc[key].as_array().and_then(|a| a.iter().find(|x| x["name"] == "acidrain")) {
            fields.insert(key.into(), v.clone());
        }
    }
    fields
}

fn terminal_doc(doc: &mut Value, fields: &Fields) -> io::Result<()> {
    let put = |map: &mut Fields, key: &str| {
        if let Some(v) = fields.get(key) { map.insert(key.into(), v.clone()); }
        else { map.remove(key); }
    };
    let root = doc.as_object_mut().ok_or_else(|| invalid("Invalid Terminal settings"))?;
    put(root, "theme");
    for key in ["schemes", "themes"] {
        if !root.contains_key(key) && !fields.contains_key(key) { continue; }
        let arr = root.entry(key).or_insert(json!([])).as_array_mut().ok_or_else(|| invalid("Invalid Terminal palette list"))?;
        match (arr.iter().position(|v| v["name"] == "acidrain"), fields.get(key)) {
            (Some(i), Some(v)) => arr[i] = v.clone(),
            (Some(i), None) => { arr.remove(i); }
            (None, Some(v)) => arr.push(v.clone()),
            _ => {}
        }
    }
    let profiles = root.entry("profiles").or_insert(json!({})).as_object_mut().ok_or_else(|| invalid("Invalid Terminal profiles"))?;
    let d = profiles.entry("defaults").or_insert(json!({})).as_object_mut().ok_or_else(|| invalid("Invalid Terminal defaults"))?;
    for k in TERM_KEYS { put(d, k); }
    Ok(())
}

fn obs_fields(bytes: Option<&[u8]>) -> Fields {
    let mut out = Fields::new();
    if let Some(b) = bytes { out.insert("file".into(), json!(b)); }
    out
}

// Older releases recorded the original settings but not the applied values.
// Reconstruct the latter from the old palette, never from later user edits.
fn legacy(u: Value, palette: &Palette, backup: &std::path::Path) -> io::Result<Recovery> {
    let mut rec = Recovery::default();
    let entries = u["registry"].as_array().ok_or_else(|| invalid("Invalid recovery record"))?;
    for (k,n) in LEGACY_VALUES {
        let entry = entries.iter().find(|r| r["key"] == k && r["name"] == n && r.get("was").is_some())
            .ok_or_else(|| invalid("Incomplete registry backup"))?;
        if !entry["was"].is_null() {
            rec.registry.before.insert(n.into(), entry["was"].clone());
        }
    }
    rec.registry.applied = LEGACY_VALUES.iter().map(|(_,name)| (name.to_string(),palette.registry[*name].clone())).collect();
    if let Some(t) = std::fs::read(backup).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
        rec.terminal.before = terminal_fields(&t);
    } else {
        let t = json!({"theme":u["terminal"]["theme"],"profiles":{"defaults":u["terminal"]["defaults"]}});
        rec.terminal.before = terminal_fields(&t);
        rec.terminal.before.retain(|_,v| !v.is_null());
    }
    rec.terminal.applied = palette.terminal.clone();
    rec.vscode_existed = u["vscode_existed"].as_bool().ok_or_else(|| invalid("Incomplete editor backup"))?;
    rec.had_colors = u["vscode_colors"].is_object();
    for k in palette.vscode.keys() {
        if let Some(v) = u["vscode_colors"].get(k) {
            rec.vscode.before.insert(k.clone(), v.clone());
        }
    }
    rec.vscode.applied = palette.vscode.clone();
    rec.obs.applied = palette.obs.clone();
    Ok(rec)
}

fn palette(c: &Config) -> Palette {
    let (p, s, w) = (rgb(Config::color(&c.primary)), rgb(Config::color(&c.secondary)), rgb(Config::color(&c.warning)));
    let shade = |t: f32| mix(BLACK, p, t);
    // Light to dark. Windows paints the taskbar and Start from the dark end, so those stay near black.
    let ramp = [mix(p, [1.; 3], 0.6), mix(p, [1.; 3], 0.4), mix(p, [1.; 3], 0.2), p, shade(0.45), shade(0.12), shade(0.05), s];
    let b = |v: f32| (v * 255.) as u8;
    let pal: Vec<u8> = ramp.iter().flat_map(|c| [b(c[0]), b(c[1]), b(c[2]), 0]).collect();
    let abgr = |c: [f32; 3]| [b(c[0]), b(c[1]), b(c[2]), 255];
    let argb = [b(p[2]), b(p[1]), b(p[0]), 0xC4];
    let registry = [
        ("AccentColor", json!([4,abgr(p)])), ("ColorizationColor", json!([4,argb])),
        ("ColorizationAfterglow", json!([4,argb])), ("AccentColorMenu", json!([4,abgr(p)])),
        ("StartColorMenu", json!([4,abgr(ramp[5])])), ("AccentPalette", json!([3,pal])),
        ("ColorPrevalence", json!([4,1u32.to_le_bytes()])),
        ("DwmColorPrevalence", json!([4,1u32.to_le_bytes()])),
        ("AccentColorInactive", json!([4,abgr(shade(0.28))])),
        ("SystemUsesLightTheme", json!([4,0u32.to_le_bytes()])),
        ("AppsUseLightTheme", json!([4,0u32.to_le_bytes()])),
    ].into_iter().map(|(k,v)| (k.to_string(),v)).collect();
    let ink = "#EEF0F4";
    let lift = |c: [f32; 3]| hex(mix(c, [1.; 3], 0.35));
    let scheme = json!({
        "name": "acidrain", "background": hex(BLACK), "foreground": ink, "cursorColor": hex(p), "selectionBackground": hex(shade(0.55)),
        "black": "#15151C", "red": "#FF4D5E", "green": "#3FE08F", "yellow": "#FFC247", "blue": "#4DA3FF", "purple": "#C08BFF", "cyan": hex(s), "white": "#C9CDD8",
        "brightBlack": "#7C8294", "brightRed": "#FF8A95", "brightGreen": "#8CF0BE", "brightYellow": "#FFDB8F", "brightBlue": "#93C6FF", "brightPurple": "#DABCFF", "brightCyan": lift(s), "brightWhite": "#FFFFFF"
    });
    let theme = json!({"name": "acidrain", "window": {"applicationTheme": "dark", "useMica": false}, "tabRow": {"background": hex(BLACK) + "FF", "unfocusedBackground": hex(BLACK) + "FF"}, "tab": {"background": hex(shade(0.3)) + "FF", "unfocusedBackground": hex(BLACK) + "FF"}});
    let terminal = [
        ("schemes", scheme), ("themes", theme), ("theme", json!("acidrain")),
        ("colorScheme", json!("acidrain")), ("opacity", json!(92)), ("useAcrylic", json!(false)),
    ].into_iter().map(|(k,v)| (k.to_string(),v)).collect();
    let (bg, line, sel) = (hex(BLACK), hex(shade(0.35)), hex(shade(0.3)));
    let mut vscode = Fields::new();
    for (k, v) in [
        ("editor.background", &bg), ("sideBar.background", &bg), ("activityBar.background", &bg), ("panel.background", &bg), ("terminal.background", &bg),
        ("titleBar.activeBackground", &bg), ("titleBar.inactiveBackground", &bg), ("statusBar.background", &bg), ("editorGroupHeader.tabsBackground", &bg), ("tab.inactiveBackground", &bg),
        ("tab.activeBackground", &sel), ("list.activeSelectionBackground", &sel), ("editorGroup.border", &line), ("sideBar.border", &line), ("panel.border", &line), ("statusBar.border", &line),
        ("tab.activeBorderTop", &hex(p)), ("focusBorder", &hex(p)), ("editorCursor.foreground", &hex(p)), ("activityBarBadge.background", &hex(p)), ("button.background", &hex(p)), ("button.foreground", &"#050507".into()),
        ("textLink.foreground", &hex(s)), ("editorWarning.foreground", &hex(w)),
    ] {
        vscode.insert(k.into(), Value::String(v.clone()));
    }
    let g = |t: f32| hex(mix(BLACK, [1.; 3], t));
    let css = format!(
        "@OBSThemeMeta {{\n    name: 'Acidrain';\n    id: 'com.obsproject.Yami.Acidrain';\n    extends: 'com.obsproject.Yami';\n    author: 'acidrain';\n    dark: 'true';\n}}\n\n@OBSThemeVars {{\n    --grey1: {};\n    --grey2: {};\n    --grey3: {};\n    --grey4: {};\n    --grey5: {};\n    --grey6: {};\n    --grey7: {};\n    --grey8: {};\n    --primary: {};\n    --primary_light: {};\n    --primary_dark: {};\n    --button_bg_red: {};\n}}\n",
        g(0.36), g(0.3), g(0.2), g(0.14), g(0.1), g(0.05), g(0.02), hex(BLACK), hex(shade(0.6)), hex(shade(0.8)), hex(shade(0.35)), hex(shade(0.5))
    );
    Palette { registry, terminal, vscode, obs: obs_fields(Some(css.as_bytes())) }
}

struct Edit {
    path: PathBuf,
    before: Option<Vec<u8>>,
    after: Option<Vec<u8>>,
}

impl Edit {
    fn commit(self) -> io::Result<()> {
        if self.before == self.after { return Ok(()); }
        if let Some(data) = &self.after {
            if let Some(dir) = self.path.parent() { std::fs::create_dir_all(dir)?; }
            cfg::replace(&self.path, self.before.as_deref(), data)
        } else if cfg::read_optional(&self.path)? == self.before {
            std::fs::remove_file(self.path)
        } else {
            Err(io::Error::other("Theme file changed before removal"))
        }
    }
}

impl Recovery {
    fn settings(&mut self, path: PathBuf, code: bool, target: Option<&Fields>) -> io::Result<Option<Edit>> {
        let changes = if code { &mut self.vscode } else { &mut self.terminal };
        if target.is_none() && changes.applied.is_empty() { return Ok(None); }
        let before = cfg::read_optional(&path)?;
        let mut doc = match &before {
            Some(bytes) => match serde_json::from_slice::<Value>(bytes) {
                Ok(v) if v.is_object() => v,
                _ if target.is_some() && changes.applied.is_empty() => {
                    cfg::report(format!("Skipped {} (expected JSON without comments)", path.display()));
                    return Ok(None);
                }
                _ => return Err(invalid(&format!("Could not edit {}. Check JSON and retry.", path.display()))),
            },
            None if code && target.is_some() && path.parent().is_some_and(|p| p.exists()) => json!({}),
            None => return Ok(None),
        };
        let current = if code {
            if changes.applied.is_empty() {
                self.vscode_existed = before.is_some();
                self.had_colors = doc.get(COLORS).is_some();
            }
            match doc.get(COLORS) {
                None => Fields::new(),
                Some(Value::Object(map)) => map.clone(),
                _ => return Err(invalid("Invalid VS Code color customizations")),
            }
        } else {
            terminal_fields(&doc)
        };
        let updated = changes.plan(&current, target);
        if updated == current { return Ok(None); }
        if code {
            if updated.is_empty() && !self.had_colors {
                doc.as_object_mut().unwrap().remove(COLORS);
            } else {
                doc[COLORS] = Value::Object(updated);
            }
        } else {
            terminal_doc(&mut doc, &updated)?;
        }
        let after = if code && !self.vscode_existed && doc == json!({}) && target.is_none() {
            None
        } else {
            Some(serde_json::to_vec_pretty(&doc)?)
        };
        Ok(Some(Edit { path, before, after }))
    }

    fn obs_edit(&mut self, path: PathBuf, target: Option<&Fields>) -> io::Result<Edit> {
        let before = cfg::read_optional(&path)?;
        let updated = self.obs.plan(&obs_fields(before.as_deref()), target);
        let after = updated.get("file").cloned().map(serde_json::from_value).transpose()?;
        Ok(Edit { path, before, after })
    }

    fn save(&self, path: &std::path::Path, old: Option<&[u8]>) -> io::Result<Vec<u8>> {
        let data = serde_json::to_vec_pretty(self)?;
        cfg::replace(path, old, &data)?;
        if std::fs::read(path)? != data {
            return Err(invalid("Could not verify the theme recovery record"));
        }
        Ok(data)
    }
}

pub fn apply(c: &Config, old: &Config) -> io::Result<()> {
    change(Some(palette(c)), old, false)
}

pub fn undo(c: &Config) -> io::Result<()> {
    change(None, c, false)
}

pub fn apply_live(c: &Config, old: &Config) -> io::Result<()> {
    change(Some(palette(c)), old, true)
}

fn change(target: Option<Palette>, prior: &Config, live: bool) -> io::Result<()> {
    let path = undo_file();
    let raw = cfg::read_optional(&path)?;
    let mut rec = match &raw {
        Some(bytes) => {
            let doc: Value = serde_json::from_slice(bytes)?;
            if doc["registry"].is_array() { legacy(doc, &palette(prior), &cfg::dir().join("backup/terminal-settings.json"))? }
            else { serde_json::from_value(doc)? }
        }
        None if target.is_none() => return Ok(()),
        None => Recovery::default(),
    };
    let current = registry_values()?;
    let updated = rec.registry.plan(&current, target.as_ref().map(|v| &v.registry));
    let term = rec.settings(terminal(), false, target.as_ref().map(|v| &v.terminal))?;
    let code = rec.settings(vscode(), true, target.as_ref().map(|v| &v.vscode))?;
    let obs = if obs().parent().and_then(|d| d.parent()).is_some_and(|d| d.exists()) {
        Some(rec.obs_edit(obs(), target.as_ref().map(|v| &v.obs))?)
    } else { None };

    // All parsing and the durable write happen before changing any setting.
    // If a later write fails, the next undo can resume from this record.
    let pending = rec.save(&path, raw.as_deref())?;
    write_registry(&current, &updated)?;
    // Never make the animation loop wait for a slow app to acknowledge a
    // system broadcast. Standalone --style and --undo finish before exiting.
    if live {
        std::thread::spawn(announce);
    } else {
        announce();
    }
    for edit in [term, code, obs].into_iter().flatten() {
        edit.commit()?;
    }
    if target.is_some() {
        for changes in [&mut rec.registry, &mut rec.terminal, &mut rec.vscode, &mut rec.obs] {
            changes.previous.clear();
        }
        rec.save(&path, Some(&pending))?;
    } else if std::fs::read(&path)? == pending {
        std::fs::remove_file(path)?;
    } else {
        return Err(invalid("Recovery record changed during undo"));
    }
    Ok(())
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
const WINDOW_ATTRS: [DWMWINDOWATTRIBUTE; 5] = [
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR,
];

struct Appearance {
    pid: u32,
    original: [u32; 5],
    applied: [u32; 5],
}

thread_local! {
    static WINDOWS: std::cell::RefCell<std::collections::HashMap<isize, Appearance>> = Default::default();
}

fn window_pid(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)); }
    pid
}

fn read_attr(h: HWND, a: DWMWINDOWATTRIBUTE) -> Option<u32> {
    let mut value = 0u32;
    unsafe { DwmGetWindowAttribute(h, a, &mut value as *mut _ as _, 4).ok()?; }
    Some(value)
}

pub fn window(h: HWND, c: &Config, active: bool) {
    if !styleable(h) {
        return;
    }
    let p = rgb(Config::color(&c.primary));
    let colors = [
        1, 1, bgr(if active { p } else { mix(BLACK, p, 0.28) }),
        bgr(mix(BLACK, p, if active { 0.1 } else { 0.02 })),
        bgr(if active { [0.93, 0.94, 0.96] } else { [0.6, 0.62, 0.68] }),
    ];
    let pid = window_pid(h);
    WINDOWS.with_borrow_mut(|saved| {
        if saved.len() > 256 {
            saved.retain(|id, old| window_pid(HWND(*id as _)) == old.pid);
        }
        let id = h.0 as isize;
        if saved.get(&id).is_none_or(|old| old.pid != pid) {
            let original = std::array::from_fn(|i| {
                read_attr(h, WINDOW_ATTRS[i]).unwrap_or(if i < 2 { 0 } else { u32::MAX })
            });
            saved.insert(id, Appearance { pid, original, applied: colors });
        } else if let Some(old) = saved.get_mut(&id) {
            old.applied = colors;
        }
    });
    for (a,v) in WINDOW_ATTRS.into_iter().zip(colors) {
        attr(h,a,v);
    }
}

pub fn all_windows(c: Option<&Config>) {
    unsafe extern "system" fn cb(h: HWND, v: LPARAM) -> BOOL {
        if let Some(c) = (v.0 as *const Config).as_ref() {
            window(h, c, h == GetForegroundWindow());
        }
        true.into()
    }
    if let Some(c) = c {
        unsafe { let _ = EnumWindows(Some(cb), LPARAM(c as *const _ as isize)); }
    } else {
        for (id, old) in WINDOWS.take() {
            let h = HWND(id as _);
            if old.pid == 0 || window_pid(h) != old.pid { continue; }
            for (i, a) in WINDOW_ATTRS.into_iter().enumerate() {
                if read_attr(h,a).is_none_or(|v| v == old.applied[i]) {
                    attr(h,a,old.original[i]);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("acidrain-{}-{name}", std::process::id()));
        std::fs::create_dir(&p).unwrap();
        p
    }

    #[test]
    fn undo_preserves_user_edits_and_can_retry_after_comments() {
        let dir = sandbox("code");
        let path = dir.join("settings.json");
        let journal = dir.join("undo.json");
        let mut rec = Recovery::default();
        let mut c = Config::default();
        let original = json!({(COLORS):{"editor.background":"#111111","editor.foreground":"#eeeeee"}});
        std::fs::write(&path, original.to_string()).unwrap();
        let edit = rec.settings(path.clone(), true, Some(&palette(&c).vscode)).unwrap().unwrap();
        rec.save(&journal, None).unwrap();
        edit.commit().unwrap();
        let mut doc: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        doc[COLORS]["editorCursor.foreground"] = json!("#123456");
        doc[COLORS]["custom.addition"] = json!("keep");
        doc["editor.fontSize"] = json!(16);
        std::fs::write(&path, doc.to_string()).unwrap();
        c.primary = "#defabc".into();
        rec.settings(path.clone(), true, Some(&palette(&c).vscode)).unwrap().unwrap().commit().unwrap();
        let applied = std::fs::read(&path).unwrap();
        std::fs::write(&path, "// comments\n{}").unwrap();
        assert!(rec.settings(path.clone(), true, None).is_err());
        assert!(journal.exists());
        std::fs::write(&path, applied).unwrap();
        rec.settings(path.clone(), true, None).unwrap().unwrap().commit().unwrap();
        let doc: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(doc, json!({(COLORS):{"editor.background":"#111111","editor.foreground":"#eeeeee",
            "editorCursor.foreground":"#123456","custom.addition":"keep"},"editor.fontSize":16}));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn migrates_v04_without_owning_later_editor_changes() {
        let dir = sandbox("legacy");
        let registry: Vec<_> = LEGACY_VALUES.iter().map(|(k,n)| json!({"key":k, "name":n, "was":null})).collect();
        let old = json!({"registry":registry, "vscode_existed":true, "vscode_colors":{"editor.background":"old"},
            "terminal":{"theme":"light","defaults":{"opacity":80}}});
        let colors = palette(&Config::default());
        let mut rec = legacy(old, &colors, &dir.join("absent")).unwrap();
        let mut now = colors.vscode.clone();
        now.insert("editorCursor.foreground".into(), json!("edited"));
        now.insert("custom".into(), json!(42));
        let restored = rec.vscode.plan(&now, None);
        assert_eq!(Value::Object(restored),json!({"editor.background":"old","editorCursor.foreground":"edited","custom":42}));
        assert_eq!(rec.terminal.plan(&colors.terminal, None)["opacity"],80);
        // A legacy undo must not delete values it never managed.
        let mut current = colors.registry.clone();
        current.insert("DwmColorPrevalence".into(),json!([4,[0,0,0,0]]));
        let original = rec.registry.plan(&current,None);
        assert_eq!(original.len(),4);
        assert_eq!(original["DwmColorPrevalence"],json!([4,[0,0,0,0]]));
        let themed = rec.registry.plan(&current,Some(&colors.registry));
        assert_eq!(themed["DwmColorPrevalence"],json!([4,[1,0,0,0]]));
        assert_eq!(rec.registry.plan(&themed,None),original);
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn windows_theme_keys_round_trip_without_aliasing_or_clobbering_edits() {
        let original = json!({"ColorPrevalence":[4,[1,0,0,0]],"DwmColorPrevalence":[4,[0,0,0,0]],"AppsUseLightTheme":[4,[1,0,0,0]]});
        let mut changes = Changes::default();
        let cfg = Config { primary:"#123456".into(), ..Config::default() };
        let values = palette(&cfg).registry;
        assert_eq!(values.len(),registry_keys().count());
        for (_,_,id) in registry_keys() {assert!(values.contains_key(id));}
        assert_eq!(values["AccentColor"],json!([4,[0x12,0x34,0x56,0xff]]));
        assert_eq!(values["ColorizationColor"],json!([4,[0x56,0x34,0x12,0xc4]]));
        let mut applied = changes.plan(original.as_object().unwrap(),Some(&values));
        assert_eq!(applied["AppsUseLightTheme"],json!([4,[0,0,0,0]]));
        applied.insert("AccentColor".into(),json!([4,[1,2,3,255]]));
        let second = changes.plan(&applied,Some(&palette(&Config::default()).registry));
        let mut expected = original;
        expected["AccentColor"]=json!([4,[1,2,3,255]]);
        assert_eq!(Value::Object(changes.plan(&second,None)),expected);
    }

    #[test]
    fn existing_terminal_and_obs_content_round_trips() {
        let dir = sandbox("terminal");
        let term = dir.join("settings.json");
        let obs = dir.join("theme.ovt");
        let original = json!({"schemes":[{"name":"acidrain","custom":true}],"themes":[],
            "profiles":{"defaults":{"opacity":80,"font":"mono"}},"theme":"system"});
        std::fs::write(&term, original.to_string()).unwrap();
        std::fs::write(&obs, b"personal").unwrap();
        let colors = palette(&Config::default());
        let mut rec = Recovery::default();
        for apply in [true,false] {
            rec.settings(term.clone(), false, apply.then_some(&colors.terminal)).unwrap().unwrap().commit().unwrap();
            rec.obs_edit(obs.clone(),apply.then_some(&colors.obs)).unwrap().commit().unwrap();
        }
        assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(term).unwrap()).unwrap(),original);
        assert_eq!(std::fs::read(obs).unwrap(),b"personal");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn no_writes_before_a_durable_backup_and_no_clobbering_late_edits() {
        let dir = sandbox("locked");
        let path = dir.join("settings.json");
        std::fs::write(&path,b"{}").unwrap();
        let mut rec = Recovery::default();
        let edit = rec.settings(path.clone(),true,Some(&palette(&Config::default()).vscode)).unwrap().unwrap();
        assert!(rec.save(&dir.join("missing/undo.json"),None).is_err());
        assert_eq!(std::fs::read(&path).unwrap(),b"{}");
        std::fs::write(&path,b"late change").unwrap();
        assert!(edit.commit().is_err());
        assert_eq!(std::fs::read(&path).unwrap(),b"late change");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
