//! Plays the Remote Desktop app: loads the plugin through VirtualChannelGetInstance, hands it a
//! stand-in channel manager and channel, and checks bytes travel both ways between the channel
//! and a stand-in ScanBridge client listening on 127.0.0.1:47501.

use std::ffi::c_void;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid(u32, u16, u16, [u8; 8]);
const IID_IWTSPLUGIN: Guid = Guid(0xA123_0201, 0x1439, 0x4E62, [0xA4, 0x14, 0x19, 0x0D, 0x0A, 0xC3, 0xD4, 0x0E]);

type Qi = unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32;
type Ref = unsafe extern "system" fn(*mut c_void) -> u32;

#[repr(C)]
struct Unk {
    qi: Qi,
    add: Ref,
    rel: Ref,
}

#[allow(non_snake_case)]
unsafe fn VirtualChannelGetInstance(riid: *const Guid, count: *mut u32, objs: *mut *mut c_void) -> i32 {
    scanbridge_rdp::VirtualChannelGetInstance(riid as *const scanbridge_rdp::GUID, count, objs)
}

static WRITTEN: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static LISTENER_CB: Mutex<usize> = Mutex::new(0);
static CLOSED: Mutex<bool> = Mutex::new(false);

unsafe extern "system" fn qi(_: *mut c_void, _: *const Guid, _: *mut *mut c_void) -> i32 {
    0x8000_4002u32 as i32
}
unsafe extern "system" fn one(_: *mut c_void) -> u32 {
    1
}

// Stand-in channel manager.
#[repr(C)]
struct MgrVtbl {
    base: Unk,
    create_listener: unsafe extern "system" fn(*mut c_void, *const u8, u32, *mut c_void, *mut *mut c_void) -> i32,
}
unsafe extern "system" fn create_listener(_: *mut c_void, name: *const u8, _: u32, cb: *mut c_void, out: *mut *mut c_void) -> i32 {
    let name = std::ffi::CStr::from_ptr(name as *const _).to_str().unwrap();
    assert_eq!(name, "SCANBRDG");
    ((**(cb as *const *const Unk)).add)(cb);
    *LISTENER_CB.lock().unwrap() = cb as usize;
    *out = std::ptr::null_mut();
    0
}
static MGR_VTBL: MgrVtbl = MgrVtbl { base: Unk { qi, add: one, rel: one }, create_listener };
#[repr(C)]
struct Obj(*const c_void);
unsafe impl Sync for Obj {}

// Stand-in channel.
#[repr(C)]
struct ChanVtbl {
    base: Unk,
    write: unsafe extern "system" fn(*mut c_void, u32, *const u8, *mut c_void) -> i32,
    close: unsafe extern "system" fn(*mut c_void) -> i32,
}
unsafe extern "system" fn chan_write(_: *mut c_void, n: u32, buf: *const u8, _: *mut c_void) -> i32 {
    WRITTEN.lock().unwrap().extend_from_slice(std::slice::from_raw_parts(buf, n as usize));
    0
}
unsafe extern "system" fn chan_close(_: *mut c_void) -> i32 {
    *CLOSED.lock().unwrap() = true;
    0
}
static CHAN_VTBL: ChanVtbl = ChanVtbl { base: Unk { qi, add: one, rel: one }, write: chan_write, close: chan_close };

#[repr(C)]
struct PluginVtbl {
    base: Unk,
    initialize: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
}
#[repr(C)]
struct ListenerVtbl {
    base: Unk,
    on_new: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut u16, *mut i32, *mut *mut c_void) -> i32,
}
#[repr(C)]
struct ChanCbVtbl {
    base: Unk,
    on_data: unsafe extern "system" fn(*mut c_void, u32, *const u8) -> i32,
    on_close: unsafe extern "system" fn(*mut c_void) -> i32,
}

fn wait_for(what: &str, cond: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(5);
    while !cond() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn bytes_travel_both_ways() {
    let client = TcpListener::bind("127.0.0.1:47501").expect("port 47501 is free for the test");
    unsafe {
        let mut count = 0u32;
        assert_eq!(VirtualChannelGetInstance(&IID_IWTSPLUGIN, &mut count, std::ptr::null_mut()), 0);
        assert_eq!(count, 1);
        let mut plugin: *mut c_void = std::ptr::null_mut();
        assert_eq!(VirtualChannelGetInstance(&IID_IWTSPLUGIN, &mut count, &mut plugin), 0);
        let pv = &**(plugin as *const *const PluginVtbl);

        let mgr = Obj(&MGR_VTBL as *const MgrVtbl as *const c_void);
        let mgr_ptr = &mgr as *const Obj as *mut c_void;
        assert_eq!((pv.initialize)(plugin, mgr_ptr), 0);

        let lcb = *LISTENER_CB.lock().unwrap() as *mut c_void;
        assert!(!lcb.is_null());
        let chan = Obj(&CHAN_VTBL as *const ChanVtbl as *const c_void);
        let chan_ptr = &chan as *const Obj as *mut c_void;
        let mut accept = 0i32;
        let mut ccb: *mut c_void = std::ptr::null_mut();
        assert_eq!(((**(lcb as *const *const ListenerVtbl)).on_new)(lcb, chan_ptr, std::ptr::null_mut(), &mut accept, &mut ccb), 0);
        assert_eq!(accept, 1);
        let cv = &**(ccb as *const *const ChanCbVtbl);

        // Server -> client, sent before the plugin has even connected (it buffers).
        let req = b"{\"type\":\"list\"}\n";
        assert_eq!((cv.on_data)(ccb, req.len() as u32, req.as_ptr()), 0);

        let (mut sock, _) = client.accept().unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut got = vec![0u8; req.len()];
        sock.read_exact(&mut got).unwrap();
        assert_eq!(&got, req);

        // Client -> server, bigger than one channel write.
        let answer: Vec<u8> = (0..50_000u32).map(|i| (i % 251) as u8).collect();
        sock.write_all(&answer).unwrap();
        wait_for("the answer in the channel", || WRITTEN.lock().unwrap().len() >= answer.len());
        assert_eq!(*WRITTEN.lock().unwrap(), answer);

        // The client hangs up: the plugin closes the channel.
        drop(sock);
        wait_for("the channel to close", || *CLOSED.lock().unwrap());

        (cv.on_close)(ccb);
        ((**(ccb as *const *const Unk)).rel)(ccb);
        ((**(lcb as *const *const Unk)).rel)(lcb);
        ((**(plugin as *const *const Unk)).rel)(plugin);
    }
}
