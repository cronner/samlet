//! Den fælles skals farver og den mørke titellinje i Windows.

use egui::Color32;

pub const RAIL_BG: Color32 = Color32::from_rgb(0x0f, 0x13, 0x1c);
pub const RAIL_EDGE: Color32 = Color32::from_rgb(0x22, 0x29, 0x36);
pub const RAIL_ACTIVE: Color32 = Color32::from_rgb(0x1b, 0x22, 0x30);
pub const RAIL_HOVER: Color32 = Color32::from_rgb(0x16, 0x1c, 0x28);
pub const TEXT: Color32 = Color32::from_rgb(0xf1, 0xf4, 0xf8);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0xc6, 0xce, 0xda);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x8b, 0x96, 0xa8);

/// Mørk titellinje og kant i Windows 10/11, så vinduet passer til den mørke skal.
pub fn title_bar_dark(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    let bgr = |r: u32, g: u32, b: u32| r | (g << 8) | (b << 16);
    let bg = bgr(0x0f, 0x13, 0x1c);
    let text = bgr(0xf1, 0xf4, 0xf8);
    unsafe {
        let set = |attr: u32, v: u32| {
            let _ = windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(
                hwnd as _,
                attr,
                &v as *const u32 as *const _,
                4,
            );
        };
        set(20, 1); // DWMWA_USE_IMMERSIVE_DARK_MODE
        set(35, bg); // titellinjens farve
        set(34, bg); // kantens farve
        set(36, text); // titellinjens tekstfarve
    }
}
