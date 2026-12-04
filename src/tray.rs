//! The client's icon in the Windows notification area (next to the clock): it keeps running
//! there, a click opens its window, closing the window puts it back there, and the menu on a
//! right-click opens it or quits. Starting the client again opens the one already running.

/// The program's icon: a white scanner on a blue rounded square, `size` pixels, RGBA.
pub fn icon_rgba(size: u32) -> Vec<u8> {
    let s = size as f32 / 24.0;
    let mut px = vec![0u8; (size * size * 4) as usize];
    // Distance to a rounded rectangle (negative inside).
    let rounded = |x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let (hx, hy) = ((x1 - x0) / 2.0 - r, (y1 - y0) / 2.0 - r);
        let (dx, dy) = (((x - cx).abs() - hx).max(0.0), ((y - cy).abs() - hy).max(0.0));
        (dx * dx + dy * dy).sqrt() - r + (((x - cx).abs() - hx).max((y - cy).abs() - hy)).min(0.0)
    };
    let segment = |x: f32, y: f32, ax: f32, ay: f32, bx: f32, by: f32| {
        let (vx, vy, wx, wy) = (bx - ax, by - ay, x - ax, y - ay);
        let t = ((wx * vx + wy * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
        ((wx - t * vx).powi(2) + (wy - t * vy).powi(2)).sqrt()
    };
    let half = (0.9 * s).max(0.75);
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let full = size as f32;
            let bg = (0.5 - rounded(fx, fy, 0.0, 0.0, full, full, 5.0 * s)).clamp(0.0, 1.0);
            if bg <= 0.0 {
                continue;
            }
            let (u, v) = (fx / s, fy / s);
            let body = (rounded(u, v, 4.5, 13.0, 19.5, 19.0, 2.0).abs() * s - half).max(-1.0);
            let lid = [
                segment(u, v, 6.0, 13.0, 8.0, 5.0),
                segment(u, v, 8.0, 5.0, 16.0, 5.0),
                segment(u, v, 16.0, 5.0, 18.0, 13.0),
            ]
            .into_iter()
            .fold(f32::MAX, f32::min)
                * s
                - half;
            let lights = (((u - 15.5).powi(2) + (v - 16.5).powi(2)).sqrt().min(((u - 17.5).powi(2) + (v - 16.5).powi(2)).sqrt()) - 0.9) * s;
            let white = (0.5 - body.min(lid).min(lights)).clamp(0.0, 1.0);
            let (r, g, b) = (0x1E as f32, 0x78 as f32, 0xD2 as f32);
            let mix = |c: f32| (c + (255.0 - c) * white).round() as u8;
            let i = ((y * size + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&[mix(r), mix(g), mix(b), (bg * 255.0).round() as u8]);
        }
    }
    px
}

#[cfg(windows)]
pub use win::{hide_window, open_running, start};

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicIsize, Ordering};

    const CLASS: &str = "ScanBridgeClientTray";
    const WM_TRAY: u32 = 0x8000 + 1; // WM_APP + 1: the icon was clicked
    const WM_OPEN: u32 = 0x8000 + 2; // WM_APP + 2: another start asks to open the window
    const HWND_MESSAGE: isize = -3;
    const NIM_ADD: u32 = 0;
    const NIM_DELETE: u32 = 2;
    const NIF_MESSAGE: u32 = 1;
    const NIF_ICON: u32 = 2;
    const NIF_TIP: u32 = 4;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_CONTEXTMENU: u32 = 0x007B;
    const MENU_OPEN: usize = 1;
    const MENU_QUIT: usize = 2;

    /// The client's own window (eframe's) and the tray's message window.
    static APP: AtomicIsize = AtomicIsize::new(0);
    static TRAY: AtomicIsize = AtomicIsize::new(0);
    static ICON: AtomicIsize = AtomicIsize::new(0);
    static TASKBAR_CREATED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

    #[repr(C)]
    struct WndClassW {
        style: u32,
        wnd_proc: unsafe extern "system" fn(isize, u32, usize, isize) -> isize,
        cls_extra: i32,
        wnd_extra: i32,
        instance: isize,
        icon: isize,
        cursor: isize,
        background: isize,
        menu_name: *const u16,
        class_name: *const u16,
    }

    #[repr(C)]
    struct NotifyIconDataW {
        size: u32,
        hwnd: isize,
        id: u32,
        flags: u32,
        callback_message: u32,
        icon: isize,
        tip: [u16; 128],
        state: u32,
        state_mask: u32,
        info: [u16; 256],
        timeout_or_version: u32,
        info_title: [u16; 64],
        info_flags: u32,
        guid: [u8; 16],
        balloon_icon: isize,
    }

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(c: *const WndClassW) -> u16;
        fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: isize, menu: isize, instance: isize, param: *mut c_void) -> isize;
        fn DefWindowProcW(h: isize, msg: u32, w: usize, l: isize) -> isize;
        fn FindWindowExW(parent: isize, after: isize, class: *const u16, title: *const u16) -> isize;
        fn PostMessageW(h: isize, msg: u32, w: usize, l: isize) -> i32;
        fn ShowWindow(h: isize, cmd: i32) -> i32;
        fn IsIconic(h: isize) -> i32;
        fn SetForegroundWindow(h: isize) -> i32;
        fn CreatePopupMenu() -> isize;
        fn AppendMenuW(menu: isize, flags: u32, id: usize, text: *const u16) -> i32;
        fn SetMenuDefaultItem(menu: isize, item: u32, by_position: u32) -> i32;
        fn TrackPopupMenu(menu: isize, flags: u32, x: i32, y: i32, reserved: i32, h: isize, rect: *const c_void) -> i32;
        fn DestroyMenu(menu: isize) -> i32;
        fn GetCursorPos(p: *mut Point) -> i32;
        fn GetSystemMetrics(index: i32) -> i32;
        fn CreateIcon(instance: isize, w: i32, h: i32, planes: u8, bits: u8, and: *const u8, xor: *const u8) -> isize;
        fn RegisterWindowMessageW(name: *const u16) -> u32;
    }
    #[link(name = "shell32")]
    extern "system" {
        fn Shell_NotifyIconW(msg: u32, data: *mut NotifyIconDataW) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> isize;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// A client is already running in this session: ask it to open its window. True if so.
    pub fn open_running() -> bool {
        let class = wide(CLASS);
        let h = unsafe { FindWindowExW(HWND_MESSAGE, 0, class.as_ptr(), std::ptr::null()) };
        h != 0 && unsafe { PostMessageW(h, WM_OPEN, 0, 0) } != 0
    }

    /// Puts the icon in the notification area for the client window `app` (call on the
    /// window's own thread, while it is starting).
    pub fn start(app: isize) {
        APP.store(app, Ordering::SeqCst);
        let class = wide(CLASS);
        unsafe {
            let wc = WndClassW {
                style: 0,
                wnd_proc,
                cls_extra: 0,
                wnd_extra: 0,
                instance: GetModuleHandleW(std::ptr::null()),
                icon: 0,
                cursor: 0,
                background: 0,
                menu_name: std::ptr::null(),
                class_name: class.as_ptr(),
            };
            RegisterClassW(&wc);
            let h = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, HWND_MESSAGE, 0, GetModuleHandleW(std::ptr::null()), std::ptr::null_mut());
            TRAY.store(h, Ordering::SeqCst);
            TASKBAR_CREATED.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Ordering::SeqCst);
            let size = GetSystemMetrics(49 /* SM_CXSMICON */).clamp(16, 64) as u32;
            let rgba = super::icon_rgba(size);
            let bgra: Vec<u8> = rgba.chunks(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
            let and = vec![0u8; (size * size / 8) as usize];
            ICON.store(CreateIcon(GetModuleHandleW(std::ptr::null()), size as i32, size as i32, 1, 32, and.as_ptr(), bgra.as_ptr()), Ordering::SeqCst);
            add_icon();
        }
        crate::model::log_line(false, "Client icon added to the notification area");
    }

    fn data() -> NotifyIconDataW {
        let mut tip = [0u16; 128];
        for (o, c) in tip.iter_mut().zip("ScanBridge client: sharing this computer's scanners".encode_utf16().take(127)) {
            *o = c;
        }
        NotifyIconDataW {
            size: std::mem::size_of::<NotifyIconDataW>() as u32,
            hwnd: TRAY.load(Ordering::SeqCst),
            id: 1,
            flags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            callback_message: WM_TRAY,
            icon: ICON.load(Ordering::SeqCst),
            tip,
            state: 0,
            state_mask: 0,
            info: [0; 256],
            timeout_or_version: 0,
            info_title: [0; 64],
            info_flags: 0,
            guid: [0; 16],
            balloon_icon: 0,
        }
    }

    fn add_icon() {
        let mut d = data();
        unsafe { Shell_NotifyIconW(NIM_ADD, &mut d) };
    }

    fn remove_icon() {
        let mut d = data();
        unsafe { Shell_NotifyIconW(NIM_DELETE, &mut d) };
    }

    pub fn show_window() {
        let h = APP.load(Ordering::SeqCst);
        if h != 0 {
            unsafe {
                ShowWindow(h, if IsIconic(h) != 0 { 9 /* SW_RESTORE */ } else { 5 /* SW_SHOW */ });
                SetForegroundWindow(h);
            }
        }
    }

    /// Closing the window only hides it: the client keeps sharing the scanners.
    pub fn hide_window() {
        let h = APP.load(Ordering::SeqCst);
        if h != 0 {
            unsafe { ShowWindow(h, 0 /* SW_HIDE */) };
        }
    }

    fn quit() {
        crate::model::log_line(false, "Client closed from the notification area");
        remove_icon();
        std::process::exit(0);
    }

    fn menu(h: isize) {
        unsafe {
            let m = CreatePopupMenu();
            AppendMenuW(m, 0, MENU_OPEN, wide("Open ScanBridge client").as_ptr());
            AppendMenuW(m, 0x800 /* MF_SEPARATOR */, 0, std::ptr::null());
            AppendMenuW(m, 0, MENU_QUIT, wide("Quit (scanners are no longer shared)").as_ptr());
            SetMenuDefaultItem(m, MENU_OPEN as u32, 0);
            let mut p = Point { x: 0, y: 0 };
            GetCursorPos(&mut p);
            // Needed so the menu closes when the person clicks elsewhere.
            SetForegroundWindow(h);
            let chosen = TrackPopupMenu(m, 0x0100 /* TPM_RETURNCMD */ | 0x0020 /* TPM_RIGHTBUTTON */, p.x, p.y, 0, h, std::ptr::null()) as usize;
            DestroyMenu(m);
            match chosen {
                MENU_OPEN => show_window(),
                MENU_QUIT => quit(),
                _ => {}
            }
        }
    }

    unsafe extern "system" fn wnd_proc(h: isize, msg: u32, w: usize, l: isize) -> isize {
        match msg {
            WM_TRAY => {
                match (l & 0xFFFF) as u32 {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => show_window(),
                    WM_RBUTTONUP | WM_CONTEXTMENU => menu(h),
                    _ => {}
                }
                0
            }
            WM_OPEN => {
                show_window();
                0
            }
            // Explorer restarted: put the icon back.
            m if m != 0 && m == TASKBAR_CREATED.load(Ordering::SeqCst) => {
                add_icon();
                0
            }
            _ => DefWindowProcW(h, msg, w, l),
        }
    }
}
