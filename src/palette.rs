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
pub struct Picker(Option<JoinHandle<Option<u32>>>);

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

impl Picker {
    pub fn open(&mut self, rgb: u32) {
        if self.0.is_some() {
            return;
        }
        self.0 = Some(std::thread::spawn(move || {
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
            unsafe { ChooseColorW(&mut dialog) }
                .as_bool()
                .then(|| swap(dialog.rgbResult.0))
        }));
    }

    pub fn selected(&mut self) -> Option<serde_json::Value> {
        if !self.0.as_ref()?.is_finished() {
            return None;
        }
        let rgb = self.0.take()?.join().ok()??;
        Some(
            serde_json::json!({"primary":format!("#{rgb:06x}"), "secondary":format!("#{:06x}", complement(rgb))}),
        )
    }
}

#[test]
fn complementary_colors_and_windows_byte_order() {
    assert_eq!(swap(0xff123456), 0x563412);
    assert_eq!(complement(0xff0000), 0x00ffff);
    assert_eq!(complement(complement(0x387ab0)), 0x387ab0);
    assert_ne!(complement(0x808080), 0x808080);
}
