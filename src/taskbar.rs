//! Antal ulæste beskeder som et rødt mærke på Samlets ikon i proceslinjen.
//! Ikonet tegnes på ny med tallet og sættes på vinduet med `WM_SETICON`, så både
//! proceslinjeknappen og opgavelisten viser det.

use std::sync::atomic::{AtomicUsize, Ordering};

/// De ikoner, vi selv har sat på vinduet (0 = ingen endnu). De ryddes, når de skiftes ud.
static BIG: AtomicUsize = AtomicUsize::new(0);
static SMALL: AtomicUsize = AtomicUsize::new(0);

/// Sætter vinduets ikoner: et mærke med `count` ulæste, eller det almindelige ved 0.
pub fn set_unread(hwnd: isize, count: usize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateIconFromResourceEx, DestroyIcon, GetSystemMetrics, LR_DEFAULTCOLOR, SendMessageW, ICON_BIG, ICON_SMALL,
        SM_CXSMICON, WM_SETICON,
    };
    if hwnd == 0 {
        return;
    }
    unsafe {
        let small = GetSystemMetrics(SM_CXSMICON).clamp(16, 64) as usize;
        for (which, size, slot) in [(ICON_BIG, 64usize, &BIG), (ICON_SMALL, small, &SMALL)] {
            let rgba = crate::icon::badged(size, count);
            let png = crate::icon::png(&rgba, size as u32, size as u32);
            let icon = CreateIconFromResourceEx(png.as_ptr(), png.len() as u32, 1, 0x0003_0000, size as i32, size as i32, LR_DEFAULTCOLOR);
            if icon.is_null() {
                continue;
            }
            // (det gamle ikon fra winit røres ikke; kun vores egne tidligere ikoner ryddes)
            SendMessageW(hwnd as _, WM_SETICON, which as usize, icon as isize);
            let old = slot.swap(icon as usize, Ordering::SeqCst);
            if old != 0 && old != icon as usize {
                DestroyIcon(old as _);
            }
        }
    }
}
