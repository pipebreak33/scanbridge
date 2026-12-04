//! Memory handles and the small hidden window that carries "pages are ready" back onto the
//! scanning program's own thread. Non-Windows builds use plain memory so the logic can be tested.

use crate::twain::EntryPoint;

/// Memory handed to the scanning program: through the TWAIN manager's functions when it gave
/// them (TWAIN 2), else Windows' movable global memory, which TWAIN 1 programs free themselves.
#[derive(Clone, Copy, Default)]
pub struct Mem {
    pub entry: Option<EntryPoint>,
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GlobalAlloc(flags: u32, bytes: usize) -> usize;
    fn GlobalLock(h: usize) -> *mut u8;
    fn GlobalUnlock(h: usize) -> i32;
    fn GlobalFree(h: usize) -> usize;
}

impl Mem {
    /// A handle holding `bytes`, zero-filled; 0 when out of memory.
    pub fn alloc(&self, bytes: usize) -> usize {
        if let Some(f) = self.entry.and_then(|e| e.mem_allocate) {
            return unsafe { f(bytes as u32) };
        }
        #[cfg(windows)]
        unsafe {
            GlobalAlloc(0x0042, bytes) // GHND: movable, zero-filled
        }
        #[cfg(not(windows))]
        {
            let b = vec![0u8; bytes.max(1)].into_boxed_slice();
            Box::into_raw(b) as *mut u8 as usize
        }
    }

    pub fn lock(&self, h: usize) -> *mut u8 {
        if let Some(f) = self.entry.and_then(|e| e.mem_lock) {
            return unsafe { f(h) as *mut u8 };
        }
        #[cfg(windows)]
        unsafe {
            GlobalLock(h)
        }
        #[cfg(not(windows))]
        {
            h as *mut u8
        }
    }

    pub fn unlock(&self, h: usize) {
        if let Some(f) = self.entry.and_then(|e| e.mem_unlock) {
            unsafe { f(h) };
            return;
        }
        #[cfg(windows)]
        unsafe {
            GlobalUnlock(h);
        }
    }

    /// Frees a handle this driver made and kept (never one the program owns).
    #[allow(unused_variables)]
    pub fn free(&self, h: usize, bytes: usize) {
        if h == 0 {
            return;
        }
        if let Some(f) = self.entry.and_then(|e| e.mem_free) {
            unsafe { f(h) };
            return;
        }
        #[cfg(windows)]
        unsafe {
            GlobalFree(h);
        }
        #[cfg(not(windows))]
        unsafe {
            drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(h as *mut u8, bytes.max(1))));
        }
    }

    /// Writes `data` into a new handle.
    pub fn handle_with(&self, data: &[u8]) -> Option<usize> {
        let h = self.alloc(data.len());
        if h == 0 {
            return None;
        }
        let p = self.lock(h);
        if p.is_null() {
            self.free(h, data.len());
            return None;
        }
        unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len()) };
        self.unlock(h);
        Some(h)
    }
}

/// The message posted to the hidden window when the scan has finished.
pub const WM_SCANBRIDGE_READY: u32 = 0x8000 + 0x2B1; // WM_APP + 0x2B1

#[cfg(windows)]
mod win {
    use std::ffi::c_void;

    #[repr(C)]
    struct WndClassW {
        style: u32,
        wnd_proc: unsafe extern "system" fn(usize, u32, usize, isize) -> isize,
        cls_extra: i32,
        wnd_extra: i32,
        instance: usize,
        icon: usize,
        cursor: usize,
        background: usize,
        menu_name: *const u16,
        class_name: *const u16,
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(c: *const WndClassW) -> u16;
        fn UnregisterClassW(name: *const u16, instance: usize) -> i32;
        fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: isize, menu: usize, instance: usize, param: *mut c_void) -> usize;
        fn DestroyWindow(h: usize) -> i32;
        fn DefWindowProcW(h: usize, msg: u32, w: usize, l: isize) -> isize;
        fn PostMessageW(h: usize, msg: u32, w: usize, l: isize) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleExW(flags: u32, addr: *const c_void, out: *mut usize) -> i32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    const CLASS: &str = "ScanBridgeTwainEvents";

    pub fn module() -> usize {
        let mut m = 0usize;
        unsafe { GetModuleHandleExW(0x4 | 0x2, module as *const c_void, &mut m) };
        m
    }

    unsafe extern "system" fn wnd_proc(h: usize, msg: u32, w: usize, l: isize) -> isize {
        if msg == super::WM_SCANBRIDGE_READY {
            crate::announce_from_window();
            return 0;
        }
        DefWindowProcW(h, msg, w, l)
    }

    /// A message-only window on the calling (the scanning program's) thread.
    pub fn create() -> usize {
        let class = wide(CLASS);
        let wc = WndClassW {
            style: 0,
            wnd_proc,
            cls_extra: 0,
            wnd_extra: 0,
            instance: module(),
            icon: 0,
            cursor: 0,
            background: 0,
            menu_name: std::ptr::null(),
            class_name: class.as_ptr(),
        };
        unsafe {
            RegisterClassW(&wc); // already registered is fine
            CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, -3 /* HWND_MESSAGE */, 0, module(), std::ptr::null_mut())
        }
    }

    pub fn destroy(h: usize) {
        if h != 0 {
            unsafe {
                DestroyWindow(h);
                UnregisterClassW(wide(CLASS).as_ptr(), module());
            }
        }
    }

    pub fn post_ready(h: usize) {
        if h != 0 {
            unsafe { PostMessageW(h, super::WM_SCANBRIDGE_READY, 0, 0) };
        }
    }
}

#[cfg(windows)]
pub use win::{create as create_window, destroy as destroy_window, post_ready};

#[cfg(not(windows))]
pub fn create_window() -> usize {
    0
}
#[cfg(not(windows))]
pub fn destroy_window(_h: usize) {}
#[cfg(not(windows))]
pub fn post_ready(_h: usize) {}

/// ScanBridge.exe, installed in the 64-bit Program Files folder (also seen from 32-bit programs).
pub fn scanbridge_exe() -> Option<std::path::PathBuf> {
    for var in ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"] {
        if let Ok(dir) = std::env::var(var) {
            let p = std::path::Path::new(&dir).join("ScanBridge").join("ScanBridge.exe");
            if p.exists() {
                return Some(p);
            }
        }
    }
    None
}

fn app_dir() -> std::path::PathBuf {
    let base = std::env::var_os("APPDATA").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("ScanBridge")
}

/// The user's own hand-off folder, shared with ScanBridge (`%APPDATA%\ScanBridge\handoff`).
pub fn handoff_dir() -> std::path::PathBuf {
    app_dir().join("handoff")
}

/// Where the driver writes down what scanning programs asked of it:
/// `%APPDATA%\ScanBridge\twain.log` (1 MB, then one older file is kept).
pub fn log_path() -> std::path::PathBuf {
    app_dir().join("twain.log")
}

pub fn log(msg: &str) {
    use std::io::Write;
    let path = log_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if std::fs::metadata(&path).map(|m| m.len() > 1 << 20).unwrap_or(false) {
        let _ = std::fs::rename(&path, path.with_extension("old.log"));
    }
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (days, rest) = (secs / 86_400, secs % 86_400);
    // Civil date from days since 1970 (UTC).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + (month <= 2) as i64;
    let line = format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC [{}] {msg}\r\n",
        rest / 3600,
        rest / 60 % 60,
        rest % 60,
        std::process::id()
    );
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = f.write_all(line.as_bytes());
    }
}

/// Tells the person directly (the scanning program would only say that no file came back).
#[cfg(windows)]
pub fn tell(parent: usize, text: &str) {
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(h: usize, text: *const u16, caption: *const u16, flags: u32) -> i32;
    }
    let w = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    unsafe { MessageBoxW(parent, w(text).as_ptr(), w("ScanBridge").as_ptr(), 0x30 /* warning */ | 0x10000 /* foreground */) };
}
#[cfg(not(windows))]
pub fn tell(_parent: usize, _text: &str) {}
