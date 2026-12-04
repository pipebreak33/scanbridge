//! ScanBridge's scanner driver (a TWAIN data source, installed on the Remote Desktop server as
//! `twain_32\ScanBridge\ScanBridge.ds` and `twain_64\ScanBridge\ScanBridge.ds`).
//!
//! Programs that scan through TWAIN (Microsoft Access databases with a scanning control or
//! module, document systems, ...) see "ScanBridge" as a scanner. When they ask for pages, the
//! driver writes the
//! program's settings to `param.ini`, starts `ScanBridge.exe /datasource` in the same session and
//! waits for it to close, then reads the pages from the multi-page TIFF it left behind. Because
//! ScanBridge runs in the user's own Remote Desktop session, the scanner it uses is the one on the
//! user's own computer, reached through the Remote Desktop connection.
//!
//! When the program asks for no scanner window, ScanBridge gets `/autoscan`: it scans with the
//! user's last settings and hands the pages over without a click.

#![allow(clippy::missing_safety_doc)]

mod caps;
mod image;
mod sys;
mod twain;

use caps::{read_incoming, Caps};
use image::{Page, Shaped};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::Mutex;
use sys::Mem;
use twain::*;

#[cfg_attr(not(windows), allow(dead_code))]
struct Ds {
    state: u8,
    app: Identity,
    me: Identity,
    mem: Mem,
    caps: Caps,
    show_ui: bool,
    hwnd: usize,
    /// Changes whenever a scan starts or is abandoned, so a late result is ignored.
    generation: u64,
    /// An event waiting to reach the program (MSG_XFERREADY or MSG_CLOSEDSREQ).
    pending: Option<u16>,
    pages: VecDeque<Page>,
    transferred: u32,
    current: Option<Shaped>,
    mem_row: usize,
    file: SetupFileXfer,
    /// The multi-page file being filled (path, format, pages so far).
    multi: Option<(std::path::PathBuf, u16, Vec<Shaped>)>,
}

static DS: Mutex<Option<Ds>> = Mutex::new(None);
static ENTRY: Mutex<Option<EntryPoint>> = Mutex::new(None);
static LAST_CC: Mutex<u16> = Mutex::new(TWCC_SUCCESS);

fn identity(id: u32) -> Identity {
    Identity {
        id,
        version: Version { major: 1, minor: 0, language: 2 /* TWLG_ENGLISH */, country: 1, info: str32("1.0") },
        protocol_major: 2,
        protocol_minor: 4,
        supported_groups: DG_CONTROL | DG_IMAGE | DF_DS2,
        manufacturer: str32("ScanBridge"),
        product_family: str32("ScanBridge"),
        product_name: str32("ScanBridge"),
    }
}

fn default_file() -> SetupFileXfer {
    let mut name = [0u8; 256];
    let path = std::env::temp_dir().join("TWAIN.TMP");
    for (o, b) in name.iter_mut().zip(path.to_string_lossy().bytes().take(255)) {
        *o = b;
    }
    SetupFileXfer { file_name: name, format: TWFF_BMP, vref_num: 0 }
}

fn fail(cc: u16) -> u16 {
    *LAST_CC.lock().unwrap() = cc;
    TWRC_FAILURE
}

unsafe fn rd<T: Copy>(p: *mut c_void) -> T {
    std::ptr::read_unaligned(p as *const T)
}
unsafe fn wr<T: Copy>(p: *mut c_void, v: T) {
    std::ptr::write_unaligned(p as *mut T, v)
}

/// The driver's single entry point, called by the TWAIN manager for the scanning program.
#[no_mangle]
pub unsafe extern "system" fn DS_Entry(origin: *mut Identity, dg: u32, dat: u16, msg: u16, data: *mut c_void) -> u16 {
    let rc = std::panic::catch_unwind(|| unsafe { dispatch(origin, dg, dat, msg, data) }).unwrap_or_else(|_| fail(TWCC_BUMMER));
    // Every request except the steady stream of "is this message yours?" goes in the log.
    if !(dat == DAT_EVENT && rc == TWRC_NOTDSEVENT) {
        let cc = if rc == TWRC_FAILURE { format!(" (condition {})", cc_name(*LAST_CC.lock().unwrap())) } else { String::new() };
        let what = if dat == DAT_CAPABILITY && !data.is_null() {
            let c: Capability = rd(data);
            format!(" {}", cap_name(c.cap))
        } else {
            String::new()
        };
        sys::log(&format!("{} {}{} -> {}{}", dat_name(dat), msg_name(msg), what, rc_name(rc), cc));
    }
    rc
}

fn dat_name(d: u16) -> String {
    match d {
        DAT_NULL => "NULL".into(),
        DAT_CAPABILITY => "CAPABILITY".into(),
        DAT_EVENT => "EVENT".into(),
        DAT_IDENTITY => "IDENTITY".into(),
        DAT_PENDINGXFERS => "PENDINGXFERS".into(),
        DAT_SETUPMEMXFER => "SETUPMEMXFER".into(),
        DAT_SETUPFILEXFER => "SETUPFILEXFER".into(),
        DAT_STATUS => "STATUS".into(),
        DAT_USERINTERFACE => "USERINTERFACE".into(),
        DAT_XFERGROUP => "XFERGROUP".into(),
        DAT_ENTRYPOINT => "ENTRYPOINT".into(),
        DAT_IMAGEINFO => "IMAGEINFO".into(),
        DAT_IMAGELAYOUT => "IMAGELAYOUT".into(),
        DAT_IMAGEMEMXFER => "IMAGEMEMXFER".into(),
        DAT_IMAGENATIVEXFER => "IMAGENATIVEXFER".into(),
        DAT_IMAGEFILEXFER => "IMAGEFILEXFER".into(),
        other => format!("DAT {other:#06x}"),
    }
}

fn msg_name(m: u16) -> String {
    match m {
        MSG_GET => "GET".into(),
        MSG_GETCURRENT => "GETCURRENT".into(),
        MSG_GETDEFAULT => "GETDEFAULT".into(),
        MSG_SET => "SET".into(),
        MSG_RESET => "RESET".into(),
        MSG_QUERYSUPPORT => "QUERYSUPPORT".into(),
        MSG_RESETALL => "RESETALL".into(),
        MSG_OPENDS => "OPENDS".into(),
        MSG_CLOSEDS => "CLOSEDS".into(),
        MSG_ENABLEDS => "ENABLEDS".into(),
        MSG_DISABLEDS => "DISABLEDS".into(),
        MSG_ENABLEDSUIONLY => "ENABLEDSUIONLY".into(),
        MSG_PROCESSEVENT => "PROCESSEVENT".into(),
        MSG_ENDXFER => "ENDXFER".into(),
        MSG_STOPFEEDER => "STOPFEEDER".into(),
        other => format!("MSG {other:#06x}"),
    }
}

fn cap_name(c: u16) -> String {
    let known = [
        (CAP_XFERCOUNT, "CAP_XFERCOUNT"),
        (ICAP_COMPRESSION, "ICAP_COMPRESSION"),
        (ICAP_PIXELTYPE, "ICAP_PIXELTYPE"),
        (ICAP_UNITS, "ICAP_UNITS"),
        (ICAP_XFERMECH, "ICAP_XFERMECH"),
        (CAP_FEEDERENABLED, "CAP_FEEDERENABLED"),
        (CAP_SUPPORTEDCAPS, "CAP_SUPPORTEDCAPS"),
        (CAP_INDICATORS, "CAP_INDICATORS"),
        (CAP_UICONTROLLABLE, "CAP_UICONTROLLABLE"),
        (CAP_DUPLEXENABLED, "CAP_DUPLEXENABLED"),
        (ICAP_BRIGHTNESS, "ICAP_BRIGHTNESS"),
        (ICAP_CONTRAST, "ICAP_CONTRAST"),
        (ICAP_IMAGEFILEFORMAT, "ICAP_IMAGEFILEFORMAT"),
        (ICAP_FRAMES, "ICAP_FRAMES"),
        (ICAP_XRESOLUTION, "ICAP_XRESOLUTION"),
        (ICAP_YRESOLUTION, "ICAP_YRESOLUTION"),
        (ICAP_SUPPORTEDSIZES, "ICAP_SUPPORTEDSIZES"),
        (ICAP_THRESHOLD, "ICAP_THRESHOLD"),
        (ICAP_BITDEPTH, "ICAP_BITDEPTH"),
    ];
    known.iter().find(|k| k.0 == c).map(|k| k.1.to_string()).unwrap_or_else(|| format!("cap {c:#06x}"))
}

fn rc_name(rc: u16) -> &'static str {
    match rc {
        TWRC_SUCCESS => "success",
        TWRC_FAILURE => "FAILED",
        TWRC_CHECKSTATUS => "adjusted",
        TWRC_CANCEL => "cancelled",
        TWRC_DSEVENT => "driver event",
        TWRC_NOTDSEVENT => "not ours",
        TWRC_XFERDONE => "transfer done",
        _ => "other",
    }
}

fn cc_name(cc: u16) -> &'static str {
    match cc {
        TWCC_BUMMER => "internal error",
        TWCC_LOWMEMORY => "out of memory",
        TWCC_MAXCONNECTIONS => "already open",
        TWCC_OPERATIONERROR => "operation failed",
        TWCC_BADVALUE => "value not accepted",
        TWCC_SEQERROR => "wrong order",
        TWCC_BADPROTOCOL => "request not supported",
        TWCC_CAPUNSUPPORTED => "setting not supported",
        TWCC_CAPBADOPERATION => "setting can't be changed",
        _ => "other",
    }
}

fn name_of(b: &[u8; 34]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

unsafe fn dispatch(origin: *mut Identity, dg: u32, dat: u16, msg: u16, data: *mut c_void) -> u16 {
    if data.is_null() && !(dg == DG_CONTROL && dat == DAT_IDENTITY && msg == MSG_CLOSEDS) {
        return fail(TWCC_BADVALUE);
    }
    match (dg, dat, msg) {
        (DG_CONTROL, DAT_IDENTITY, MSG_GET) => {
            let mut id: Identity = rd(data);
            let keep = id.id;
            id = identity(keep);
            wr(data, id);
            TWRC_SUCCESS
        }
        (DG_CONTROL, DAT_ENTRYPOINT, MSG_SET) => {
            let e: EntryPoint = rd(data);
            *ENTRY.lock().unwrap() = Some(e);
            if let Some(ds) = DS.lock().unwrap().as_mut() {
                ds.mem.entry = Some(e);
            }
            TWRC_SUCCESS
        }
        (DG_CONTROL, DAT_STATUS, MSG_GET) => {
            let mut cc = LAST_CC.lock().unwrap();
            wr(data, Status { condition_code: *cc, data: 0 });
            *cc = TWCC_SUCCESS;
            TWRC_SUCCESS
        }
        (DG_CONTROL, DAT_IDENTITY, MSG_OPENDS) => {
            let mut g = DS.lock().unwrap();
            if g.is_some() {
                return fail(TWCC_MAXCONNECTIONS);
            }
            let given: Identity = rd(data);
            let me = identity(given.id);
            wr(data, me);
            *g = Some(Ds {
                state: 4,
                app: if origin.is_null() { identity(0) } else { std::ptr::read_unaligned(origin) },
                me,
                mem: Mem { entry: *ENTRY.lock().unwrap() },
                caps: Caps::default(),
                show_ui: true,
                hwnd: 0,
                generation: 0,
                pending: None,
                pages: VecDeque::new(),
                transferred: 0,
                current: None,
                mem_row: 0,
                file: default_file(),
                multi: None,
            });
            if let Some(ds) = g.as_ref() {
                let a = ds.app;
                sys::log(&format!("opened by {} / {} (TWAIN {}.{})", name_of(&a.manufacturer), name_of(&a.product_name), { a.protocol_major }, { a.protocol_minor }));
            }
            TWRC_SUCCESS
        }
        (DG_CONTROL, DAT_IDENTITY, MSG_CLOSEDS) => {
            if let Some(ds) = DS.lock().unwrap().take() {
                sys::destroy_window(ds.hwnd);
            }
            TWRC_SUCCESS
        }
        _ => {
            let mut g = DS.lock().unwrap();
            let Some(ds) = g.as_mut() else { return fail(TWCC_SEQERROR) };
            let (rc, wake) = with_ds(ds, dg, dat, msg, data);
            drop(g);
            if let Some(h) = wake {
                sys::post_ready(h);
            }
            rc
        }
    }
}

/// Everything that needs an open driver. The second value asks to wake the event window.
unsafe fn with_ds(ds: &mut Ds, dg: u32, dat: u16, msg: u16, data: *mut c_void) -> (u16, Option<usize>) {
    let rc = match (dg, dat, msg) {
        (DG_CONTROL, DAT_CAPABILITY, _) => capability(ds, msg, data),
        (DG_CONTROL, DAT_USERINTERFACE, MSG_ENABLEDS) => enable(ds, data),
        (DG_CONTROL, DAT_USERINTERFACE, MSG_DISABLEDS) => {
            if ds.state < 5 {
                return (fail(TWCC_SEQERROR), None);
            }
            disable(ds);
            TWRC_SUCCESS
        }
        (DG_CONTROL, DAT_USERINTERFACE, MSG_ENABLEDSUIONLY) => fail(TWCC_CAPUNSUPPORTED),
        (DG_CONTROL, DAT_EVENT, MSG_PROCESSEVENT) => process_event(ds, data),
        (DG_CONTROL, DAT_PENDINGXFERS, MSG_ENDXFER) => {
            if ds.state < 6 {
                return (fail(TWCC_SEQERROR), None);
            }
            ds.pages.pop_front();
            ds.current = None;
            ds.mem_row = 0;
            ds.transferred += 1;
            if ds.caps.page_limit().is_some_and(|n| ds.transferred >= n) {
                ds.pages.clear();
            }
            let count = ds.pages.len() as u16;
            wr(data, PendingXfers { count, eoj: 0 });
            if count == 0 {
                ds.state = 5;
                // All pages are in: the scanner window is already closed, so ask the program to
                // close the driver (programs that showed no window simply disable it themselves).
                ds.pending = Some(MSG_CLOSEDSREQ);
                return (TWRC_SUCCESS, Some(ds.hwnd));
            }
            ds.state = 6;
            TWRC_SUCCESS
        }
        (DG_CONTROL, DAT_PENDINGXFERS, MSG_GET) => {
            wr(data, PendingXfers { count: ds.pages.len() as u16, eoj: 0 });
            TWRC_SUCCESS
        }
        (DG_CONTROL, DAT_PENDINGXFERS, MSG_RESET) | (DG_CONTROL, DAT_PENDINGXFERS, MSG_STOPFEEDER) => {
            if ds.state != 6 {
                return (fail(TWCC_SEQERROR), None);
            }
            ds.pages.clear();
            ds.current = None;
            ds.state = 5;
            wr(data, PendingXfers { count: 0, eoj: 0 });
            ds.pending = Some(MSG_CLOSEDSREQ);
            return (TWRC_SUCCESS, Some(ds.hwnd));
        }
        (DG_CONTROL, DAT_SETUPMEMXFER, MSG_GET) => {
            let row = current(ds).map(|s| s.row_bytes() as u32).unwrap_or(64);
            let preferred = (64 * 1024 / row.max(1)).max(1) * row;
            wr(data, SetupMemXfer { min_buf_size: row, max_buf_size: preferred.max(1 << 20), preferred });
            TWRC_SUCCESS
        }
        (DG_CONTROL, DAT_SETUPFILEXFER, MSG_GET) => {
            wr(data, ds.file);
            TWRC_SUCCESS
        }
        (DG_CONTROL, DAT_SETUPFILEXFER, MSG_GETDEFAULT) => {
            wr(data, default_file());
            TWRC_SUCCESS
        }
        (DG_CONTROL, DAT_SETUPFILEXFER, MSG_RESET) => {
            ds.file = default_file();
            wr(data, ds.file);
            TWRC_SUCCESS
        }
        (DG_CONTROL, DAT_SETUPFILEXFER, MSG_SET) => {
            let f: SetupFileXfer = rd(data);
            sys::log(&format!("file wanted: {} as {}", file_path(&f).display(), format_name(f.format)));
            if !FILE_FORMATS.contains(&f.format) {
                return (fail(TWCC_BADVALUE), None);
            }
            ds.file = f;
            TWRC_SUCCESS
        }
        (DG_CONTROL, DAT_XFERGROUP, MSG_GET) => {
            wr(data, DG_IMAGE);
            TWRC_SUCCESS
        }
        (DG_IMAGE, DAT_IMAGEINFO, MSG_GET) => {
            if ds.state < 6 {
                return (fail(TWCC_SEQERROR), None);
            }
            let dpi = fix32(ds.caps.dpi());
            let pt = ds.caps.pixel_type();
            let Some(s) = current(ds) else { return (fail(TWCC_SEQERROR), None) };
            let (spp, bps) = if s.bits == 24 { (3, [8, 8, 8, 0, 0, 0, 0, 0]) } else { (1, [s.bits as i16, 0, 0, 0, 0, 0, 0, 0]) };
            wr(
                data,
                ImageInfo {
                    x_resolution: dpi,
                    y_resolution: dpi,
                    image_width: s.width as i32,
                    image_length: s.height as i32,
                    samples_per_pixel: spp,
                    bits_per_sample: bps,
                    bits_per_pixel: s.bits as i16,
                    planar: 0,
                    pixel_type: pt as i16,
                    compression: 0,
                },
            );
            TWRC_SUCCESS
        }
        (DG_IMAGE, DAT_IMAGELAYOUT, MSG_GET) | (DG_IMAGE, DAT_IMAGELAYOUT, MSG_GETCURRENT) => {
            wr(data, ImageLayout { frame: ds.caps.frame, document_number: 1, page_number: ds.transferred + 1, frame_number: 1 });
            TWRC_SUCCESS
        }
        (DG_IMAGE, DAT_IMAGELAYOUT, MSG_GETDEFAULT) => {
            wr(data, ImageLayout { frame: caps::letter(), document_number: 1, page_number: 1, frame_number: 1 });
            TWRC_SUCCESS
        }
        (DG_IMAGE, DAT_IMAGELAYOUT, MSG_SET) => {
            let l: ImageLayout = rd(data);
            match ds.caps.set(ICAP_FRAMES, caps::Incoming::Frame(l.frame)) {
                Ok(false) => TWRC_SUCCESS,
                Ok(true) => TWRC_CHECKSTATUS,
                Err(cc) => fail(cc),
            }
        }
        (DG_IMAGE, DAT_IMAGELAYOUT, MSG_RESET) => {
            ds.caps.reset(ICAP_FRAMES);
            wr(data, ImageLayout { frame: ds.caps.frame, document_number: 1, page_number: 1, frame_number: 1 });
            TWRC_SUCCESS
        }
        (DG_IMAGE, DAT_IMAGENATIVEXFER, MSG_GET) => native_xfer(ds, data),
        (DG_IMAGE, DAT_IMAGEMEMXFER, MSG_GET) => memory_xfer(ds, data),
        (DG_IMAGE, DAT_IMAGEFILEXFER, MSG_GET) => file_xfer(ds),
        _ => fail(TWCC_BADPROTOCOL),
    };
    (rc, None)
}

unsafe fn capability(ds: &mut Ds, msg: u16, data: *mut c_void) -> u16 {
    if msg == MSG_RESETALL {
        if ds.state != 4 {
            return fail(TWCC_SEQERROR);
        }
        ds.caps.reset_all();
        return TWRC_SUCCESS;
    }
    let mut c: Capability = rd(data);
    if !ds.caps.supported(c.cap) {
        return fail(TWCC_CAPUNSUPPORTED);
    }
    let give = |c: &mut Capability, con: u16, h: usize| {
        c.con_type = con;
        c.h_container = h;
        wr(data, *c);
    };
    match msg {
        MSG_GET | MSG_GETCURRENT | MSG_GETDEFAULT => match ds.caps.container(c.cap, msg, &ds.mem) {
            Ok((con, h)) => {
                give(&mut c, con, h);
                TWRC_SUCCESS
            }
            Err(cc) => fail(cc),
        },
        MSG_QUERYSUPPORT => {
            let mut out = TWTY_INT32.to_le_bytes().to_vec();
            out.extend_from_slice(&ds.caps.query_flags(c.cap).to_le_bytes());
            match ds.mem.handle_with(&out) {
                Some(h) => {
                    give(&mut c, TWON_ONEVALUE, h);
                    TWRC_SUCCESS
                }
                None => fail(TWCC_LOWMEMORY),
            }
        }
        MSG_RESET => {
            ds.caps.reset(c.cap);
            match ds.caps.container(c.cap, MSG_GETCURRENT, &ds.mem) {
                Ok((con, h)) => {
                    give(&mut c, con, h);
                    TWRC_SUCCESS
                }
                Err(cc) => fail(cc),
            }
        }
        MSG_SET => {
            if ds.state > 4 && c.cap != CAP_XFERCOUNT {
                return fail(TWCC_SEQERROR);
            }
            if c.h_container == 0 {
                return fail(TWCC_BADVALUE);
            }
            let p = ds.mem.lock(c.h_container);
            if p.is_null() {
                return fail(TWCC_BADVALUE);
            }
            let incoming = read_incoming(c.con_type, p);
            ds.mem.unlock(c.h_container);
            match incoming.and_then(|v| ds.caps.set(c.cap, v)) {
                Ok(false) => TWRC_SUCCESS,
                Ok(true) => TWRC_CHECKSTATUS,
                Err(cc) => fail(cc),
            }
        }
        _ => fail(TWCC_CAPBADOPERATION),
    }
}

/// The program asked for pages: hand the settings to ScanBridge and start it.
unsafe fn enable(ds: &mut Ds, data: *mut c_void) -> u16 {
    if ds.state != 4 {
        return fail(TWCC_SEQERROR);
    }
    let ui: UserInterface = rd(data);
    ds.show_ui = ui.show_ui != 0;
    sys::log(&format!("{} asks for pages, scanner window {}", name_of(&ds.app.product_name), if ds.show_ui { "shown" } else { "hidden" }));
    let Some(exe) = sys::scanbridge_exe() else {
        sys::log("ScanBridge.exe was not found in Program Files\\ScanBridge");
        sys::tell(ui.h_parent, "ScanBridge.exe was not found in Program Files\\ScanBridge.\n\nInstall ScanBridge on this server (Install on the Remote Desktop server) and try again.");
        return fail(TWCC_OPERATIONERROR);
    };
    let dir = sys::handoff_dir();
    let result = dir.join("pages.tiff");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        sys::log(&format!("can't make {}: {e}", dir.display()));
        return fail(TWCC_OPERATIONERROR);
    }
    let _ = std::fs::remove_file(&result);
    let _ = std::fs::write(dir.join("param.ini"), ds.caps.params());
    ds.hwnd = sys::create_window();
    ds.generation += 1;
    ds.state = 5;
    ds.pending = None;
    ds.pages.clear();
    ds.transferred = 0;
    ds.multi = None;
    let generation = ds.generation;
    let auto = !ds.show_ui;
    let parent = ui.h_parent;
    sys::log(&format!("starting {}{}", exe.display(), if auto { " /datasource /autoscan" } else { " /datasource" }));
    std::thread::spawn(move || {
        let mut cmd = std::process::Command::new(&exe);
        cmd.arg("/datasource");
        if auto {
            cmd.arg("/autoscan");
        }
        let pages = match cmd.status() {
            Err(e) => {
                sys::log(&format!("ScanBridge.exe could not be started: {e}"));
                sys::tell(parent, &format!("ScanBridge could not be started:\n{e}"));
                Vec::new()
            }
            Ok(status) if !result.exists() => {
                sys::log(&format!("ScanBridge closed ({status}) without pages (cancelled, or no scanner was reached)"));
                Vec::new()
            }
            Ok(status) => match image::read_pages(&result) {
                Ok(p) => {
                    sys::log(&format!("ScanBridge closed ({status}) with {} page(s)", p.len()));
                    p
                }
                Err(e) => {
                    sys::log(&format!("the pages ScanBridge left could not be read: {e}"));
                    Vec::new()
                }
            },
        };
        let _ = std::fs::remove_file(&result);
        deliver(generation, pages);
    });
    TWRC_SUCCESS
}

/// ScanBridge closed: keep its pages and tell the program (through the event window, which runs
/// on the program's own thread).
fn deliver(generation: u64, pages: Vec<Page>) {
    let mut g = DS.lock().unwrap();
    let Some(ds) = g.as_mut() else { return };
    if ds.generation != generation || ds.state != 5 {
        return;
    }
    ds.pending = Some(if pages.is_empty() { MSG_CLOSEDSREQ } else { MSG_XFERREADY });
    ds.pages = pages.into();
    let h = ds.hwnd;
    drop(g);
    sys::post_ready(h);
}

fn disable(ds: &mut Ds) {
    sys::destroy_window(ds.hwnd);
    ds.hwnd = 0;
    ds.generation += 1;
    ds.pending = None;
    ds.pages.clear();
    ds.current = None;
    ds.mem_row = 0;
    ds.state = 4;
}

/// Hands a waiting event over; moves to "transfer ready" for MSG_XFERREADY.
fn take_event(ds: &mut Ds) -> Option<u16> {
    let ev = ds.pending.take()?;
    if ev == MSG_XFERREADY {
        ds.state = 6;
    }
    Some(ev)
}

#[repr(C)]
struct WinMsg {
    hwnd: usize,
    message: u32,
}

unsafe fn process_event(ds: &mut Ds, data: *mut c_void) -> u16 {
    let mut ev: twain::Event = rd(data);
    ev.message = MSG_NULL;
    let ours = ev.p_event != 0 && {
        let m = &*(ev.p_event as *const WinMsg);
        m.hwnd == ds.hwnd && m.message == sys::WM_SCANBRIDGE_READY
    };
    let rc = if ds.state >= 5 {
        match take_event(ds) {
            Some(e) => {
                ev.message = e;
                TWRC_DSEVENT
            }
            None if ours => TWRC_DSEVENT,
            None => TWRC_NOTDSEVENT,
        }
    } else {
        TWRC_NOTDSEVENT
    };
    wr(data, ev);
    rc
}

/// The event window got "pages are ready" without the program passing it through
/// MSG_PROCESSEVENT (TWAIN 2 programs using callbacks): tell the TWAIN manager instead.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn announce_from_window() {
    let mut g = DS.lock().unwrap();
    let Some(ds) = g.as_mut() else { return };
    let Some(dsm) = ds.mem.entry.and_then(|e| e.dsm_entry) else { return };
    let Some(ev) = take_event(ds) else { return };
    let (mut me, mut app) = (ds.me, ds.app);
    drop(g);
    unsafe { dsm(&mut me, &mut app, DG_CONTROL, DAT_NULL, ev, std::ptr::null_mut()) };
}

fn current(ds: &mut Ds) -> Option<&Shaped> {
    if ds.current.is_none() {
        let p = ds.pages.front()?;
        ds.current = Some(image::shape(p, ds.caps.pixel_type(), ds.caps.threshold()));
        ds.mem_row = 0;
    }
    ds.current.as_ref()
}

unsafe fn native_xfer(ds: &mut Ds, data: *mut c_void) -> u16 {
    if ds.state != 6 {
        return fail(TWCC_SEQERROR);
    }
    let dpi = ds.caps.dpi();
    let mem = ds.mem;
    let Some(s) = current(ds) else { return fail(TWCC_SEQERROR) };
    let Some(h) = mem.handle_with(&image::dib(s, dpi)) else { return fail(TWCC_LOWMEMORY) };
    wr(data, h);
    ds.state = 7;
    TWRC_XFERDONE
}

unsafe fn memory_xfer(ds: &mut Ds, data: *mut c_void) -> u16 {
    if ds.state != 6 && ds.state != 7 {
        return fail(TWCC_SEQERROR);
    }
    let mut x: ImageMemXfer = rd(data);
    let mem = ds.mem;
    let start = ds.mem_row;
    let Some(s) = current(ds) else { return fail(TWCC_SEQERROR) };
    let rb = s.row_bytes();
    let length = x.memory.length as usize;
    let rows = (length / rb).min(s.height as usize - start);
    if rows == 0 {
        return fail(TWCC_BADVALUE);
    }
    let handle = x.memory.flags & TWMF_HANDLE != 0;
    let dst = if handle { mem.lock(x.memory.the_mem) } else { x.memory.the_mem as *mut u8 };
    if dst.is_null() {
        return fail(TWCC_BADVALUE);
    }
    for r in 0..rows {
        std::ptr::copy_nonoverlapping(s.row(start + r).as_ptr(), dst.add(r * rb), rb);
    }
    if handle {
        mem.unlock(x.memory.the_mem);
    }
    let height = s.height as usize;
    x.compression = 0;
    x.bytes_per_row = rb as u32;
    x.columns = s.width;
    x.rows = rows as u32;
    x.x_offset = 0;
    x.y_offset = start as u32;
    x.bytes_written = (rows * rb) as u32;
    wr(data, x);
    ds.mem_row = start + rows;
    ds.state = 7;
    if ds.mem_row >= height {
        TWRC_XFERDONE
    } else {
        TWRC_SUCCESS
    }
}

fn file_xfer(ds: &mut Ds) -> u16 {
    if ds.state != 6 {
        return fail(TWCC_SEQERROR);
    }
    let dpi = ds.caps.dpi();
    let format = ds.file.format;
    let path = file_path(&ds.file);
    let Some(s) = current(ds).cloned() else { return fail(TWCC_SEQERROR) };
    let written = match format {
        TWFF_TIFF => image::write_tiff(&s, dpi, &path),
        TWFF_JFIF => image::write_jpeg(&s, dpi, &path),
        TWFF_PNG => image::write_png(&s, &path),
        TWFF_TIFFMULTI | TWFF_PDF | TWFF_PDFA => {
            // Multi-page files: each page joins the file while the program keeps the same name.
            let same = ds.multi.as_ref().is_some_and(|(p, f, _)| *p == path && *f == format);
            if !same {
                ds.multi = Some((path.clone(), format, Vec::new()));
            }
            let (_, _, pages) = ds.multi.as_mut().unwrap();
            pages.push(s);
            if format == TWFF_TIFFMULTI {
                image::write_tiff_pages(pages, dpi, &path)
            } else {
                image::write_pdf(pages, dpi, &path)
            }
        }
        _ => image::write_bmp(&s, dpi, &path),
    };
    if let Err(e) = written {
        sys::log(&format!("could not write {}: {e}", path.display()));
        return fail(TWCC_OPERATIONERROR);
    }
    sys::log(&format!("wrote {} ({})", path.display(), format_name(format)));
    ds.state = 7;
    TWRC_XFERDONE
}

fn file_path(f: &SetupFileXfer) -> std::path::PathBuf {
    let name = f.file_name;
    let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
    std::path::PathBuf::from(String::from_utf8_lossy(&name[..end]).into_owned())
}

fn format_name(f: u16) -> String {
    match f {
        TWFF_TIFF => "TIFF".into(),
        TWFF_BMP => "BMP".into(),
        TWFF_JFIF => "JPEG".into(),
        TWFF_TIFFMULTI => "multi-page TIFF".into(),
        TWFF_PNG => "PNG".into(),
        TWFF_PDF => "PDF".into(),
        TWFF_PDFA => "PDF/A".into(),
        other => format!("format {other} (not supported)"),
    }
}

#[cfg(test)]
mod tests;

/// The 32-bit build is made with panic=abort (build-windows.sh): the MinGW toolchain used for it
/// unwinds differently from Rust's 32-bit libraries, so nothing may unwind. The libraries still
/// name the unwind function, so it is given here; it is never reached.
#[cfg(all(windows, target_arch = "x86"))]
#[no_mangle]
pub extern "C" fn _Unwind_Resume() -> ! {
    std::process::abort()
}
