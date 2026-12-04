//! ScanBridge plugin for Remote Desktop apps (Windows App, Remote Desktop Connection, the Remote
//! Desktop client for Azure Virtual Desktop).
//!
//! The Remote Desktop app loads this library (registered under
//! `Software\Microsoft\Terminal Server Client\Default\AddIns\ScanBridge`, value `Name` = its
//! path) and asks it for a plugin through `VirtualChannelGetInstance`. The plugin listens for the
//! dynamic virtual channel `SCANBRDG`. Each time ScanBridge on the server opens that channel, the
//! plugin connects to the ScanBridge client on this computer (127.0.0.1, port 47501; it starts
//! the client when it isn't running) and passes bytes both ways. The plugin knows nothing about
//! scanning: it is only a pipe.
//!
//! The COM interfaces below are declared by hand (vtable layouts from tsvirtualchannels.h).

#![allow(non_snake_case, clippy::missing_safety_doc)]

use std::ffi::c_void;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type HRESULT = i32;
const S_OK: HRESULT = 0;
const E_NOINTERFACE: HRESULT = 0x8000_4002u32 as i32;
const E_POINTER: HRESULT = 0x8000_4003u32 as i32;
const E_FAIL: HRESULT = 0x8000_4005u32 as i32;

const CHANNEL_NAME: &[u8] = b"SCANBRDG\0";
const CLIENT_PORT: u16 = 47501;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct GUID {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

const IID_IUNKNOWN: GUID = GUID { d1: 0x0000_0000, d2: 0x0000, d3: 0x0000, d4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46] };
const IID_IWTSPLUGIN: GUID = GUID { d1: 0xA123_0201, d2: 0x1439, d3: 0x4E62, d4: [0xA4, 0x14, 0x19, 0x0D, 0x0A, 0xC3, 0xD4, 0x0E] };
const IID_IWTSLISTENERCALLBACK: GUID = GUID { d1: 0xA123_0203, d2: 0xD6A7, d3: 0x11D8, d4: [0xB9, 0xFD, 0x00, 0x0B, 0xDB, 0xD1, 0xF1, 0x98] };
const IID_IWTSVIRTUALCHANNELCALLBACK: GUID = GUID { d1: 0xA123_0204, d2: 0xD6A7, d3: 0x11D8, d4: [0xB9, 0xFD, 0x00, 0x0B, 0xDB, 0xD1, 0xF1, 0x98] };

// ------------------------------------------------------------------ interfaces we call

#[repr(C)]
struct UnknownVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct ChannelManagerVtbl {
    base: UnknownVtbl,
    create_listener: unsafe extern "system" fn(*mut c_void, *const u8, u32, *mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct ChannelVtbl {
    base: UnknownVtbl,
    write: unsafe extern "system" fn(*mut c_void, u32, *const u8, *mut c_void) -> HRESULT,
    close: unsafe extern "system" fn(*mut c_void) -> HRESULT,
}

unsafe fn vtbl<T>(obj: *mut c_void) -> &'static T {
    &**(obj as *const *const T)
}

// ------------------------------------------------------------------ the plugin object

#[repr(C)]
struct PluginVtbl {
    base: UnknownVtbl,
    initialize: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    connected: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    disconnected: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
    terminated: unsafe extern "system" fn(*mut c_void) -> HRESULT,
}

#[repr(C)]
struct Plugin {
    vtbl: *const PluginVtbl,
    refs: AtomicU32,
    listener: AtomicUsize,
}

static PLUGIN_VTBL: PluginVtbl = PluginVtbl {
    base: UnknownVtbl { query_interface: plugin_qi, add_ref: plugin_add_ref, release: plugin_release },
    initialize: plugin_initialize,
    connected: plugin_ok,
    disconnected: plugin_disconnected,
    terminated: plugin_terminated,
};

unsafe extern "system" fn plugin_qi(this: *mut c_void, riid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() || riid.is_null() {
        return E_POINTER;
    }
    if *riid == IID_IUNKNOWN || *riid == IID_IWTSPLUGIN {
        plugin_add_ref(this);
        *out = this;
        S_OK
    } else {
        *out = std::ptr::null_mut();
        E_NOINTERFACE
    }
}
unsafe extern "system" fn plugin_add_ref(this: *mut c_void) -> u32 {
    (*(this as *mut Plugin)).refs.fetch_add(1, Ordering::AcqRel) + 1
}
unsafe extern "system" fn plugin_release(this: *mut c_void) -> u32 {
    let left = (*(this as *mut Plugin)).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        release_listener(this as *mut Plugin);
        drop(Box::from_raw(this as *mut Plugin));
    }
    left
}
unsafe fn release_listener(p: *mut Plugin) {
    let l = (*p).listener.swap(0, Ordering::AcqRel) as *mut c_void;
    if !l.is_null() {
        (vtbl::<UnknownVtbl>(l).release)(l);
    }
}
unsafe extern "system" fn plugin_initialize(this: *mut c_void, manager: *mut c_void) -> HRESULT {
    if manager.is_null() {
        return E_POINTER;
    }
    let cb = ListenerCb::new();
    let mut listener: *mut c_void = std::ptr::null_mut();
    let hr = (vtbl::<ChannelManagerVtbl>(manager).create_listener)(manager, CHANNEL_NAME.as_ptr(), 0, cb, &mut listener);
    // The manager keeps its own reference to the callback.
    listener_release(cb);
    if hr < 0 {
        return hr;
    }
    (*(this as *mut Plugin)).listener.store(listener as usize, Ordering::Release);
    S_OK
}
unsafe extern "system" fn plugin_ok(_this: *mut c_void) -> HRESULT {
    S_OK
}
unsafe extern "system" fn plugin_disconnected(_this: *mut c_void, _reason: u32) -> HRESULT {
    S_OK
}
unsafe extern "system" fn plugin_terminated(this: *mut c_void) -> HRESULT {
    release_listener(this as *mut Plugin);
    S_OK
}

// ------------------------------------------------------------------ listener callback

#[repr(C)]
struct ListenerCbVtbl {
    base: UnknownVtbl,
    on_new_channel_connection: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut u16, *mut i32, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct ListenerCb {
    vtbl: *const ListenerCbVtbl,
    refs: AtomicU32,
}

static LISTENER_VTBL: ListenerCbVtbl = ListenerCbVtbl {
    base: UnknownVtbl { query_interface: listener_qi, add_ref: listener_add_ref, release: listener_release },
    on_new_channel_connection: on_new_channel,
};

impl ListenerCb {
    fn new() -> *mut c_void {
        Box::into_raw(Box::new(ListenerCb { vtbl: &LISTENER_VTBL, refs: AtomicU32::new(1) })) as *mut c_void
    }
}

unsafe extern "system" fn listener_qi(this: *mut c_void, riid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() || riid.is_null() {
        return E_POINTER;
    }
    if *riid == IID_IUNKNOWN || *riid == IID_IWTSLISTENERCALLBACK {
        listener_add_ref(this);
        *out = this;
        S_OK
    } else {
        *out = std::ptr::null_mut();
        E_NOINTERFACE
    }
}
unsafe extern "system" fn listener_add_ref(this: *mut c_void) -> u32 {
    (*(this as *mut ListenerCb)).refs.fetch_add(1, Ordering::AcqRel) + 1
}
unsafe extern "system" fn listener_release(this: *mut c_void) -> u32 {
    let left = (*(this as *mut ListenerCb)).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        drop(Box::from_raw(this as *mut ListenerCb));
    }
    left
}

/// The server opened the channel: accept it and start the pipe to the local client.
unsafe extern "system" fn on_new_channel(_this: *mut c_void, channel: *mut c_void, _data: *mut u16, accept: *mut i32, cb_out: *mut *mut c_void) -> HRESULT {
    if channel.is_null() || accept.is_null() || cb_out.is_null() {
        return E_POINTER;
    }
    (vtbl::<UnknownVtbl>(channel).add_ref)(channel);
    let shared = Arc::new(Shared {
        channel: channel as usize,
        closed: AtomicBool::new(false),
        state: Mutex::new(PipeState { tcp: None, pending: Vec::new() }),
    });
    let pump = shared.clone();
    std::thread::spawn(move || pump.run());
    *accept = 1;
    *cb_out = ChannelCb::new(shared);
    S_OK
}

// ------------------------------------------------------------------ one channel <-> one local connection

struct PipeState {
    tcp: Option<TcpStream>,
    pending: Vec<u8>,
}

struct Shared {
    channel: usize,
    closed: AtomicBool,
    state: Mutex<PipeState>,
}

// The channel is only used through its thread-safe Write and Close methods.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

impl Drop for Shared {
    fn drop(&mut self) {
        let ch = self.channel as *mut c_void;
        unsafe { (vtbl::<UnknownVtbl>(ch).release)(ch) };
    }
}

impl Shared {
    fn channel_write(&self, data: &[u8]) -> bool {
        let ch = self.channel as *mut c_void;
        for chunk in data.chunks(16_000) {
            let hr = unsafe { (vtbl::<ChannelVtbl>(ch).write)(ch, chunk.len() as u32, chunk.as_ptr(), std::ptr::null_mut()) };
            if hr < 0 {
                return false;
            }
        }
        true
    }

    fn channel_close(&self) {
        if !self.closed.swap(true, Ordering::AcqRel) {
            let ch = self.channel as *mut c_void;
            unsafe { (vtbl::<ChannelVtbl>(ch).close)(ch) };
        }
    }

    /// Connects to the local client (starting it when needed), then copies its answers into the
    /// channel until either side closes.
    fn run(self: Arc<Self>) {
        let Some(stream) = connect_client() else {
            let msg = b"{\"type\":\"error\",\"message\":\"ScanBridge client isn't running on this computer.\"}\n";
            self.channel_write(msg);
            self.channel_close();
            return;
        };
        let _ = stream.set_nodelay(true);
        {
            let mut st = self.state.lock().unwrap();
            if !st.pending.is_empty() {
                let mut s = &stream;
                let _ = s.write_all(&st.pending);
                st.pending.clear();
            }
            match stream.try_clone() {
                Ok(w) => st.tcp = Some(w),
                Err(_) => {
                    drop(st);
                    self.channel_close();
                    return;
                }
            }
        }
        if self.closed.load(Ordering::Acquire) {
            let _ = stream.shutdown(Shutdown::Both);
            return;
        }
        let mut reader = stream;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if !self.channel_write(&buf[..n]) {
                        break;
                    }
                }
            }
        }
        self.channel_close();
    }

    fn on_data(&self, data: &[u8]) {
        let mut st = self.state.lock().unwrap();
        match &st.tcp {
            Some(tcp) => {
                let mut t = tcp;
                if t.write_all(data).is_err() {
                    drop(st);
                    self.channel_close();
                }
            }
            None => st.pending.extend_from_slice(data),
        }
    }

    fn on_close(&self) {
        self.closed.store(true, Ordering::Release);
        if let Some(tcp) = &self.state.lock().unwrap().tcp {
            let _ = tcp.shutdown(Shutdown::Both);
        }
    }
}

fn connect_client() -> Option<TcpStream> {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], CLIENT_PORT));
    if let Ok(s) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) {
        return Some(s);
    }
    start_client();
    let until = Instant::now() + Duration::from_secs(8);
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(300));
        if let Ok(s) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) {
            return Some(s);
        }
    }
    None
}

/// Starts ScanBridge.exe --client --tray (in the notification area) from the folder this plugin was installed in.
fn start_client() {
    if let Some(dir) = module_dir() {
        let exe = dir.join("ScanBridge.exe");
        if exe.exists() {
            let _ = std::process::Command::new(exe).args(["--client", "--tray"]).spawn();
        }
    }
}

#[cfg(windows)]
fn module_dir() -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleExW(flags: u32, addr: *const c_void, out: *mut isize) -> i32;
        fn GetModuleFileNameW(module: isize, buf: *mut u16, size: u32) -> u32;
    }
    const FROM_ADDRESS: u32 = 0x4;
    const UNCHANGED_REFCOUNT: u32 = 0x2;
    unsafe {
        let mut module = 0isize;
        if GetModuleHandleExW(FROM_ADDRESS | UNCHANGED_REFCOUNT, start_client as *const c_void, &mut module) == 0 {
            return None;
        }
        let mut buf = vec![0u16; 1024];
        let n = GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) as usize;
        if n == 0 {
            return None;
        }
        let path = std::path::PathBuf::from(std::ffi::OsString::from_wide(&buf[..n]));
        path.parent().map(|p| p.to_path_buf())
    }
}

#[cfg(not(windows))]
fn module_dir() -> Option<std::path::PathBuf> {
    None
}

// ------------------------------------------------------------------ channel callback

#[repr(C)]
struct ChannelCbVtbl {
    base: UnknownVtbl,
    on_data_received: unsafe extern "system" fn(*mut c_void, u32, *const u8) -> HRESULT,
    on_close: unsafe extern "system" fn(*mut c_void) -> HRESULT,
}

#[repr(C)]
struct ChannelCb {
    vtbl: *const ChannelCbVtbl,
    refs: AtomicU32,
    shared: Arc<Shared>,
}

static CHANNEL_CB_VTBL: ChannelCbVtbl = ChannelCbVtbl {
    base: UnknownVtbl { query_interface: chcb_qi, add_ref: chcb_add_ref, release: chcb_release },
    on_data_received: chcb_data,
    on_close: chcb_close,
};

impl ChannelCb {
    fn new(shared: Arc<Shared>) -> *mut c_void {
        Box::into_raw(Box::new(ChannelCb { vtbl: &CHANNEL_CB_VTBL, refs: AtomicU32::new(1), shared })) as *mut c_void
    }
}

unsafe extern "system" fn chcb_qi(this: *mut c_void, riid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() || riid.is_null() {
        return E_POINTER;
    }
    if *riid == IID_IUNKNOWN || *riid == IID_IWTSVIRTUALCHANNELCALLBACK {
        chcb_add_ref(this);
        *out = this;
        S_OK
    } else {
        *out = std::ptr::null_mut();
        E_NOINTERFACE
    }
}
unsafe extern "system" fn chcb_add_ref(this: *mut c_void) -> u32 {
    (*(this as *mut ChannelCb)).refs.fetch_add(1, Ordering::AcqRel) + 1
}
unsafe extern "system" fn chcb_release(this: *mut c_void) -> u32 {
    let left = (*(this as *mut ChannelCb)).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        drop(Box::from_raw(this as *mut ChannelCb));
    }
    left
}
unsafe extern "system" fn chcb_data(this: *mut c_void, size: u32, buf: *const u8) -> HRESULT {
    if buf.is_null() || size == 0 {
        return S_OK;
    }
    let data = std::slice::from_raw_parts(buf, size as usize);
    (*(this as *mut ChannelCb)).shared.on_data(data);
    S_OK
}
unsafe extern "system" fn chcb_close(this: *mut c_void) -> HRESULT {
    (*(this as *mut ChannelCb)).shared.on_close();
    S_OK
}

// ------------------------------------------------------------------ entry point

/// Called by the Remote Desktop app: first to ask how many plugins this library offers (one),
/// then to get it.
#[no_mangle]
pub unsafe extern "system" fn VirtualChannelGetInstance(riid: *const GUID, count: *mut u32, objects: *mut *mut c_void) -> HRESULT {
    if riid.is_null() || count.is_null() {
        return E_POINTER;
    }
    if *riid != IID_IWTSPLUGIN {
        return E_NOINTERFACE;
    }
    if objects.is_null() {
        *count = 1;
        return S_OK;
    }
    if *count < 1 {
        *count = 1;
        return E_FAIL;
    }
    let plugin = Box::new(Plugin { vtbl: &PLUGIN_VTBL, refs: AtomicU32::new(1), listener: AtomicUsize::new(0) });
    *objects = Box::into_raw(plugin) as *mut c_void;
    *count = 1;
    S_OK
}
