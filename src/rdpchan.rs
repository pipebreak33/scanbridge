//! Server side of the scanner link that travels inside the Remote Desktop connection.
//!
//! Inside a Remote Desktop session (a full desktop or RemoteApps opened from Windows App, the
//! Remote Desktop Connection app or the web), the server opens the dynamic virtual channel
//! `SCANBRDG` for the current session. On the person's computer the ScanBridge plugin, loaded
//! by their Remote Desktop app, accepts it and passes the bytes to the ScanBridge client running
//! there. Because the data rides in the Remote Desktop connection, it works wherever that
//! connection works: through gateways, Azure Virtual Desktop and the internet, without opening
//! any network port.

use std::ffi::c_void;
use std::io::{Error, ErrorKind, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const CHANNEL_NAME: &[u8] = b"SCANBRDG\0";

type Handle = isize;

#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    event: Handle,
}

#[link(name = "wtsapi32")]
extern "system" {
    fn WTSVirtualChannelOpenEx(session: u32, name: *const u8, flags: u32) -> Handle;
    fn WTSVirtualChannelQuery(h: Handle, class: i32, buf: *mut *mut c_void, len: *mut u32) -> i32;
    fn WTSFreeMemory(p: *mut c_void);
    fn WTSVirtualChannelClose(h: Handle) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn ReadFile(h: Handle, buf: *mut u8, n: u32, done: *mut u32, ov: *mut Overlapped) -> i32;
    fn WriteFile(h: Handle, buf: *const u8, n: u32, done: *mut u32, ov: *mut Overlapped) -> i32;
    fn GetOverlappedResult(h: Handle, ov: *mut Overlapped, done: *mut u32, wait: i32) -> i32;
    fn CreateEventW(attr: *mut c_void, manual: i32, initial: i32, name: *const u16) -> Handle;
    fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
    fn CancelIoEx(h: Handle, ov: *mut Overlapped) -> i32;
    fn CloseHandle(h: Handle) -> i32;
    fn GetLastError() -> u32;
    fn GetCurrentProcess() -> Handle;
    fn DuplicateHandle(sp: Handle, sh: Handle, tp: Handle, th: *mut Handle, access: u32, inherit: i32, options: u32) -> i32;
}

const WTS_CURRENT_SESSION: u32 = 0xFFFF_FFFF;
const WTS_CHANNEL_OPTION_DYNAMIC: u32 = 0x1;
const WTS_VIRTUAL_FILE_HANDLE: i32 = 1;
const ERROR_IO_PENDING: u32 = 997;
const WAIT_OBJECT_0: u32 = 0;
const DUPLICATE_SAME_ACCESS: u32 = 2;
/// Each read gives one piece of a message, after an 8-byte header (length, flags).
const PDU_HEADER: usize = 8;
const READ_SIZE: usize = 64 * 1024;
const WRITE_CHUNK: usize = 16_000;

struct Inner {
    channel: Handle,
    file: Handle,
    timeout_ms: AtomicU32,
    closed: AtomicBool,
    pending: Mutex<(Vec<u8>, usize)>,
    read_lock: Mutex<()>,
    write_lock: Mutex<()>,
}

// The handles are plain kernel handles, usable from any thread.
unsafe impl Send for Inner {}
unsafe impl Sync for Inner {}

impl Drop for Inner {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.file);
            WTSVirtualChannelClose(self.channel);
        }
    }
}

/// One open channel to the person's computer, used like a network connection.
pub struct RdpStream(Arc<Inner>);

/// Opens the channel to the computer this session comes from. Fails when the session isn't a
/// Remote Desktop session or the person's Remote Desktop app has no ScanBridge plugin.
pub fn open() -> Result<RdpStream, String> {
    let not_there = "Your computer didn't answer through Remote Desktop (install ScanBridge as client there, then reconnect).";
    unsafe {
        let ch = WTSVirtualChannelOpenEx(WTS_CURRENT_SESSION, CHANNEL_NAME.as_ptr(), WTS_CHANNEL_OPTION_DYNAMIC);
        if ch == 0 {
            return Err(not_there.into());
        }
        let mut buf: *mut c_void = std::ptr::null_mut();
        let mut len = 0u32;
        if WTSVirtualChannelQuery(ch, WTS_VIRTUAL_FILE_HANDLE, &mut buf, &mut len) == 0 || buf.is_null() || (len as usize) < std::mem::size_of::<Handle>() {
            WTSVirtualChannelClose(ch);
            return Err(not_there.into());
        }
        let file = *(buf as *const Handle);
        WTSFreeMemory(buf);
        let mut own: Handle = 0;
        if DuplicateHandle(GetCurrentProcess(), file, GetCurrentProcess(), &mut own, 0, 0, DUPLICATE_SAME_ACCESS) == 0 {
            WTSVirtualChannelClose(ch);
            return Err(not_there.into());
        }
        Ok(RdpStream(Arc::new(Inner {
            channel: ch,
            file: own,
            timeout_ms: AtomicU32::new(u32::MAX),
            closed: AtomicBool::new(false),
            pending: Mutex::new((Vec::new(), 0)),
            read_lock: Mutex::new(()),
            write_lock: Mutex::new(()),
        })))
    }
}

struct Event(Handle);
impl Event {
    fn new() -> std::io::Result<Event> {
        let h = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, std::ptr::null()) };
        if h == 0 {
            Err(Error::last_os_error())
        } else {
            Ok(Event(h))
        }
    }
}
impl Drop for Event {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

impl Inner {
    /// One overlapped read of a channel piece; Ok(None) when the wait timed out.
    fn read_piece(&self) -> std::io::Result<Option<Vec<u8>>> {
        let ev = Event::new()?;
        let mut ov = Overlapped { internal: 0, internal_high: 0, offset: 0, offset_high: 0, event: ev.0 };
        let mut buf = vec![0u8; READ_SIZE];
        let mut got = 0u32;
        unsafe {
            if ReadFile(self.file, buf.as_mut_ptr(), buf.len() as u32, &mut got, &mut ov) == 0 {
                if GetLastError() != ERROR_IO_PENDING {
                    return Err(Error::last_os_error());
                }
                let wait = self.timeout_ms.load(Ordering::Relaxed);
                if WaitForSingleObject(ev.0, wait) != WAIT_OBJECT_0 {
                    CancelIoEx(self.file, &mut ov);
                    // Let the cancel finish; data that arrived meanwhile is still delivered.
                    if GetOverlappedResult(self.file, &mut ov, &mut got, 1) == 0 {
                        return Ok(None);
                    }
                } else if GetOverlappedResult(self.file, &mut ov, &mut got, 1) == 0 {
                    return Err(Error::last_os_error());
                }
            }
        }
        let n = got as usize;
        if n < PDU_HEADER {
            return Ok(Some(Vec::new()));
        }
        buf.truncate(n);
        Ok(Some(buf.split_off(PDU_HEADER)))
    }

    fn write_all_chunks(&self, data: &[u8]) -> std::io::Result<()> {
        let _guard = self.write_lock.lock().unwrap();
        for chunk in data.chunks(WRITE_CHUNK) {
            let ev = Event::new()?;
            let mut ov = Overlapped { internal: 0, internal_high: 0, offset: 0, offset_high: 0, event: ev.0 };
            let mut done = 0u32;
            unsafe {
                if WriteFile(self.file, chunk.as_ptr(), chunk.len() as u32, &mut done, &mut ov) == 0 {
                    if GetLastError() != ERROR_IO_PENDING {
                        return Err(Error::last_os_error());
                    }
                    if GetOverlappedResult(self.file, &mut ov, &mut done, 1) == 0 {
                        return Err(Error::last_os_error());
                    }
                }
            }
        }
        Ok(())
    }
}

impl Read for RdpStream {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let inner = &self.0;
        let _guard = inner.read_lock.lock().unwrap();
        loop {
            {
                let mut p = inner.pending.lock().unwrap();
                let (buf, pos) = &mut *p;
                if *pos < buf.len() {
                    let n = out.len().min(buf.len() - *pos);
                    out[..n].copy_from_slice(&buf[*pos..*pos + n]);
                    *pos += n;
                    return Ok(n);
                }
            }
            if inner.closed.load(Ordering::Relaxed) {
                return Ok(0);
            }
            match inner.read_piece() {
                Ok(Some(data)) if !data.is_empty() => *inner.pending.lock().unwrap() = (data, 0),
                Ok(Some(_)) => {}
                Ok(None) => return Err(Error::new(ErrorKind::TimedOut, "no data yet")),
                // A broken channel reads as the end of the stream.
                Err(_) => return Ok(0),
            }
        }
    }
}

impl Write for RdpStream {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.0.closed.load(Ordering::Relaxed) {
            return Err(Error::new(ErrorKind::BrokenPipe, "channel closed"));
        }
        self.0.write_all_chunks(data)?;
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl crate::link::Conn for RdpStream {
    fn split(&self) -> std::io::Result<Box<dyn crate::link::Conn>> {
        Ok(Box::new(RdpStream(self.0.clone())))
    }
    fn set_timeout(&self, t: Option<Duration>) {
        let ms = t.map(|d| d.as_millis().clamp(1, u32::MAX as u128 - 1) as u32).unwrap_or(u32::MAX);
        self.0.timeout_ms.store(ms, Ordering::Relaxed);
    }
    fn close(&self) {
        self.0.closed.store(true, Ordering::Relaxed);
        unsafe { CancelIoEx(self.0.file, std::ptr::null_mut()) };
    }
}
