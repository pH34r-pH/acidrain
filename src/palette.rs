//! The common dialog runs on its own thread so live meters and audio never pause.
use std::thread::JoinHandle;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, WPARAM};
use windows::Win32::UI::Controls::Dialogs::{
    ChooseColorW, CC_ENABLEHOOK, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IsWindowVisible, SetForegroundWindow, ShowWindow, SW_SHOW, WM_INITDIALOG,
};

// Windows can substitute the startup SW_HIDE flag on the first ShowWindow.
// Consume that flag before the color dialog starts its modal loop.
unsafe extern "system" fn show_picker(h: HWND, msg: u32, _: WPARAM, _: LPARAM) -> usize {
    if msg == WM_INITDIALOG {
        let _ = ShowWindow(h, SW_SHOW);
        if !IsWindowVisible(h).as_bool() {
            let _ = ShowWindow(h, SW_SHOW);
        }
        let _ = SetForegroundWindow(h);
    }
    0
}

#[derive(Default)]
pub struct Picker(Option<JoinHandle<Option<serde_json::Value>>>);

fn swap(rgb: u32) -> u32 {
    (rgb & 0xff) << 16 | (rgb & 0xff00) | (rgb >> 16 & 0xff)
}

// A half-turn in HSL leaves lightness and saturation unchanged. For neutrals
// use a contrasting neutral instead of producing two identical swatches.
fn complement(rgb: u32) -> u32 {
    let channels = [rgb >> 16 & 255, rgb >> 8 & 255, rgb & 255];
    let lo = channels.iter().min().unwrap();
    let hi = channels.iter().max().unwrap();
    if hi - lo < 12 {
        return if *hi < 128 { 0xe0e0e0 } else { 0x303030 };
    }
    channels.iter().fold(0, |out, v| (out << 8) | (hi + lo - v))
}

fn theme_patch(rgb: u32) -> serde_json::Value {
    serde_json::json!({
        "primary":format!("#{rgb:06x}"),
        "secondary":format!("#{:06x}", complement(rgb)),
        "style_windows":true
    })
}

impl Picker {
    pub fn busy(&self) -> bool {
        self.0.is_some()
    }
    pub fn open(&mut self, rgb: u32, menu: Option<String>) {
        if self.0.is_some() {
            return;
        }
        self.0 = Some(std::thread::spawn(move || {
            if let Some(name) = menu {
                match settings(&name) {
                    Ok(Choice::Color) => {}
                    Ok(Choice::Layout(layout)) => {
                        return Some(serde_json::json!({"layout":layout}))
                    }
                    Ok(Choice::Cancel) => return None,
                    Err(e) => {
                        crate::cfg::report(e);
                        return None;
                    }
                }
            }
            let mut custom = [COLORREF(0xffffff); 16];
            custom[0] = COLORREF(swap(rgb));
            custom[1] = COLORREF(swap(complement(rgb)));
            let mut dialog = CHOOSECOLORW {
                lStructSize: size_of::<CHOOSECOLORW>() as u32,
                rgbResult: COLORREF(swap(rgb)),
                lpCustColors: custom.as_mut_ptr(),
                Flags: CC_FULLOPEN | CC_RGBINIT | CC_ENABLEHOOK,
                lpfnHook: Some(show_picker),
                ..Default::default()
            };
            if !unsafe { ChooseColorW(&mut dialog) }.as_bool() {
                return None;
            }
            Some(theme_patch(swap(dialog.rgbResult.0)))
        }));
    }

    pub fn selected(&mut self) -> Option<serde_json::Value> {
        if !self.0.as_ref()?.is_finished() {
            return None;
        }
        self.0.take()?.join().ok()?
    }
}

enum Choice {
    Color,
    Layout(String),
    Cancel,
}

fn settings(active: &str) -> windows::core::Result<Choice> {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::*;
    let layouts = crate::layout::names();
    unsafe {
        let mut at = POINT::default();
        GetCursorPos(&mut at)?;
        let menu = CreatePopupMenu()?;
        let result = (|| {
            AppendMenuW(menu, MF_STRING, 1, w!("Theme color (desktop + Windows)..."))?;
            AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null())?;
            for (i, name) in layouts.iter().enumerate() {
                let valid = crate::layout::Layout::load(name).is_ok();
                let mut flags = MF_STRING;
                if !valid {
                    flags |= MF_GRAYED
                }
                if active == name {
                    flags |= MF_CHECKED
                }
                let label = match name.as_str() {
                    "classic" => "Classic",
                    "netrunner" => "Netrunner",
                    _ => name,
                };
                AppendMenuW(menu, flags, 3 + i, &HSTRING::from(label))?;
            }
            AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null())?;
            AppendMenuW(menu, MF_STRING, 2, w!("Open layouts folder"))?;
            // The non-activating desktop belongs to another thread. Give the
            // popup its own owner so the render loop stays responsive.
            let owner = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("AcidRain"),
                WS_POPUP,
                at.x,
                at.y,
                0,
                0,
                None,
                None,
                None,
                None,
            )?;
            let _ = SetForegroundWindow(owner);
            let id = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                at.x,
                at.y,
                Some(0),
                owner,
                None,
            )
            .0;
            let _ = DestroyWindow(owner);
            Ok(match id {
                1 => Choice::Color,
                2 => {
                    crate::open(&crate::cfg::dir().join("layouts").to_string_lossy());
                    Choice::Cancel
                }
                n if n >= 3 => Choice::Layout(layouts[n as usize - 3].clone()),
                _ => Choice::Cancel,
            })
        })();
        let _ = DestroyMenu(menu);
        result
    }
}

#[test]
fn complementary_colors_and_windows_byte_order() {
    let patch = theme_patch(0xff0000);
    assert_eq!(
        patch,
        serde_json::json!({"primary":"#ff0000","secondary":"#00ffff","style_windows":true})
    );
    assert_eq!(swap(0xff123456), 0x563412);
    assert_eq!(complement(0xff0000), 0x00ffff);
    assert_eq!(complement(complement(0x387ab0)), 0x387ab0);
    assert_ne!(complement(0x808080), 0x808080);
}
