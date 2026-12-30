//! Bakke-ikonet i systemkurven med menuen Vis, Skjul og Afslut.
//! Et klik på ikonet viser vinduet igen. Et nyt programstart (eller et notifikationslink)
//! kan bede om en bestemt fane via `activate`.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

/// Sat af bakken eller et link; UI-tråden tager dem.
pub static SHOW: AtomicBool = AtomicBool::new(false);
pub static HIDE: AtomicBool = AtomicBool::new(false);
pub static QUIT: AtomicBool = AtomicBool::new(false);
/// Fane der skal vises (0 = YouTube … 6 = Kalender). `usize::MAX` = ingen ønsket.
static SECTION: AtomicUsize = AtomicUsize::new(usize::MAX);

static TRAY_HWND: AtomicUsize = AtomicUsize::new(0);
static TRAY_WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
/// Antal ulæste beskeder på bakke-ikonet (0 = det almindelige ikon).
static UNREAD: AtomicUsize = AtomicUsize::new(0);
/// Bakke-ikonets HICON, så det gamle kan ryddes, når ikonet skiftes.
static TRAY_ICON: AtomicUsize = AtomicUsize::new(0);

// (egne navne: et navn som Win32's eget, fx WM_ACTIVATE, bliver overskygget af
//  glob-importet i tray_proc og får så Windows' værdi i stedet for vores)
const WM_SAMLET_TRAY: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 1;
const WM_SAMLET_ACTIVATE: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 2;
const WM_SAMLET_UPDATE: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 3;
const CMD_SHOW: usize = 1;
const CMD_HIDE: usize = 2;
const CMD_QUIT: usize = 3;
const TRAY_CLASS: &str = "samlet-tray";
const TITLE: &str = "Samlet";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn tray_wake() {
    if let Some(w) = TRAY_WAKE.get() {
        w();
    }
}

/// Viser vinduet og vælger en fane. Virker også fra en anden proces (fx et notifikationslink).
pub fn activate(section: usize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};
    let mut hwnd = TRAY_HWND.load(Ordering::SeqCst);
    if hwnd <= 1 {
        let class = wide(TRAY_CLASS);
        hwnd = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) } as usize;
    }
    if hwnd > 1 {
        unsafe {
            PostMessageW(hwnd as _, WM_SAMLET_ACTIVATE, section, 0);
        }
    }
}

/// Tager imod en fane-ønsket fra bakken eller et link.
pub fn take_section() -> Option<usize> {
    let s = SECTION.swap(usize::MAX, Ordering::SeqCst);
    (s != usize::MAX).then_some(s)
}

/// Starter bakke-ikonet (én gang). `wake` vækker UI-tråden.
pub fn install(wake: Arc<dyn Fn() + Send + Sync>) {
    let _ = TRAY_WAKE.set(Box::new(move || wake()));
    if TRAY_HWND.load(Ordering::SeqCst) == 0 {
        TRAY_HWND.store(1, Ordering::SeqCst); // starter
        let _ = std::thread::Builder::new().name("bakke".into()).spawn(tray_thread);
    }
}

/// Fjerner bakke-ikonet med det samme, så der ikke bliver et gammelt ikon tilbage.
pub fn remove() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_CLOSE};
    let hwnd = TRAY_HWND.load(Ordering::SeqCst);
    if hwnd > 1 {
        unsafe {
            SendMessageW(hwnd as _, WM_CLOSE, 0, 0);
        }
    }
}

fn icon_data(hwnd: windows_sys::Win32::Foundation::HWND) -> windows_sys::Win32::UI::Shell::NOTIFYICONDATAW {
    use windows_sys::Win32::UI::Shell::{NIF_ICON, NIF_MESSAGE, NIF_TIP, NOTIFYICONDATAW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateIconFromResourceEx, GetSystemMetrics, LR_DEFAULTCOLOR, SM_CXSMICON,
    };
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64) as usize;
    let unread = UNREAD.load(Ordering::SeqCst);
    // (ikonet er tegnet i 64 enheder og gøres blødt ved små størrelser)
    let px = crate::icon::badged(size, unread);
    let png = crate::icon::png(&px, size as u32, size as u32);
    let icon = unsafe {
        CreateIconFromResourceEx(png.as_ptr(), png.len() as u32, 1, 0x0003_0000, size as i32, size as i32, LR_DEFAULTCOLOR)
    };
    let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    d.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    d.hWnd = hwnd;
    d.uID = 1;
    d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    d.uCallbackMessage = WM_SAMLET_TRAY;
    d.hIcon = icon;
    let tip = if unread > 0 { format!("{TITLE} – {unread} ulæste") } else { TITLE.to_string() };
    for (i, c) in tip.encode_utf16().take(d.szTip.len() - 1).enumerate() {
        d.szTip[i] = c;
    }
    d
}

/// Sætter antallet af ulæste på bakke-ikonet (0 = det almindelige ikon).
pub fn set_unread(n: usize) {
    if UNREAD.swap(n, Ordering::SeqCst) == n {
        return;
    }
    use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;
    let hwnd = TRAY_HWND.load(Ordering::SeqCst);
    if hwnd > 1 {
        unsafe {
            PostMessageW(hwnd as _, WM_SAMLET_UPDATE, 0, 0);
        }
    }
}

unsafe extern "system" fn tray_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wp: usize,
    lp: isize,
) -> isize {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::Shell::{NIM_ADD, NIM_DELETE, NIM_MODIFY, Shell_NotifyIconW};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        if msg == TASKBAR_CREATED.load(Ordering::Relaxed) && msg != 0 {
            // Stifinder blev genstartet: sæt ikonet tilbage.
            let d = icon_data(hwnd);
            Shell_NotifyIconW(NIM_ADD, &d);
            let old = TRAY_ICON.swap(d.hIcon as usize, Ordering::SeqCst);
            if old != 0 && old != d.hIcon as usize {
                DestroyIcon(old as _);
            }
            return 0;
        }
        match msg {
            WM_SAMLET_UPDATE => {
                let d = icon_data(hwnd);
                Shell_NotifyIconW(NIM_MODIFY, &d);
                let old = TRAY_ICON.swap(d.hIcon as usize, Ordering::SeqCst);
                if old != 0 && old != d.hIcon as usize {
                    DestroyIcon(old as _);
                }
                0
            }
            WM_SAMLET_TRAY => {
                match (lp & 0xffff) as u32 {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                        SHOW.store(true, Ordering::SeqCst);
                        tray_wake();
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        let menu = CreatePopupMenu();
                        let vis = wide("Vis");
                        let skjul = wide("Skjul");
                        let afslut = wide("Afslut");
                        AppendMenuW(menu, MF_STRING, CMD_SHOW, vis.as_ptr());
                        AppendMenuW(menu, MF_STRING, CMD_HIDE, skjul.as_ptr());
                        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                        AppendMenuW(menu, MF_STRING, CMD_QUIT, afslut.as_ptr());
                        SetMenuDefaultItem(menu, CMD_SHOW as u32, 0);
                        let mut pt = POINT { x: 0, y: 0 };
                        GetCursorPos(&mut pt);
                        // så menuen lukker, når man klikker udenfor
                        SetForegroundWindow(hwnd);
                        let cmd = TrackPopupMenu(
                            menu,
                            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
                            pt.x,
                            pt.y,
                            0,
                            hwnd,
                            std::ptr::null(),
                        );
                        DestroyMenu(menu);
                        PostMessageW(hwnd, WM_NULL, 0, 0);
                        match cmd as usize {
                            CMD_SHOW => SHOW.store(true, Ordering::SeqCst),
                            CMD_HIDE => HIDE.store(true, Ordering::SeqCst),
                            CMD_QUIT => QUIT.store(true, Ordering::SeqCst),
                            _ => return 0,
                        }
                        tray_wake();
                    }
                    _ => {}
                }
                0
            }
            WM_SAMLET_ACTIVATE => {
                SECTION.store(wp, Ordering::SeqCst);
                SHOW.store(true, Ordering::SeqCst);
                tray_wake();
                0
            }
            WM_CLOSE => {
                let d = icon_data(hwnd);
                Shell_NotifyIconW(NIM_DELETE, &d);
                DestroyIcon(d.hIcon);
                let old = TRAY_ICON.swap(0, Ordering::SeqCst);
                if old != 0 && old != d.hIcon as usize {
                    DestroyIcon(old as _);
                }
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                TRAY_HWND.store(0, Ordering::SeqCst);
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn tray_thread() {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{NIM_ADD, Shell_NotifyIconW};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        let inst = GetModuleHandleW(std::ptr::null());
        let class = wide(TRAY_CLASS);
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(tray_proc);
        wc.hInstance = inst;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let tc = wide("TaskbarCreated");
        TASKBAR_CREATED.store(RegisterWindowMessageW(tc.as_ptr()), Ordering::Relaxed);
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            std::ptr::null(),
            0,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            inst,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            TRAY_HWND.store(0, Ordering::SeqCst);
            return;
        }
        TRAY_HWND.store(hwnd as usize, Ordering::SeqCst);
        let d = icon_data(hwnd);
        Shell_NotifyIconW(NIM_ADD, &d);
        TRAY_ICON.store(d.hIcon as usize, Ordering::SeqCst);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
