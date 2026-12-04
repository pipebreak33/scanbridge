//! The link between the client (the person's own computer, where the scanner is plugged in) and
//! the server (the remote desktop where documents are scanned into).
//!
//! A simple link: the client program (`--client`) listens on a TCP port and shares its scanners;
//! the server program connects to it, lists those scanners and asks for scans.
//!
//! Wire format: one JSON line per message, a page's bytes follow its `page` line.
//! * server -> client: `{"type":"list"}` or `{"type":"scan","request":..,"transfer":..}`
//! * client -> server: `{"type":"scanners",..}`, then for a scan any number of `progress`,
//!   `page` (+ bytes), `skipped`, ending with `done` or `error`.
//!
//! Page transfer follows the server settings: raw
//! pixels when "Raw image transfer" is on, JPEG at the set quality (default 70) when lossy
//! compression is allowed, otherwise lossless PNG whose effort follows the ZIP level (default 4).

use crate::imaging::Page;
use crate::scanner::{self, Backend, ScanMsg, ScanRequest, ScannerInfo};
use image::DynamicImage;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const DEFAULT_PORT: u16 = 47501;

/// How pages travel back to the server.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Transfer {
    pub raw: bool,
    pub lossy: bool,
    pub jpeg_quality: u8,
    pub zip_level: u8,
}

impl Default for Transfer {
    fn default() -> Self {
        Transfer::from_settings(&crate::model::ClientConfig::default())
    }
}

impl Transfer {
    pub fn from_settings(c: &crate::model::ClientConfig) -> Self {
        Transfer {
            raw: c.raw_communication_only,
            lossy: c.allow_lossy_compression,
            jpeg_quality: c.jpeg_compression_level.clamp(1, 100),
            zip_level: c.zip_compression_level.min(9),
        }
    }
}

/// Where the server looks for the client over the network, and which computer must answer there.
#[derive(Clone, Debug)]
pub struct ClientTarget {
    pub addr: String,
    /// The computer the session was opened from; a different computer answering is ignored.
    pub expect: Option<String>,
}

/// The address in Server settings, else the computer this person's remote desktop session was
/// opened from, else (only outside a remote session) this computer. Inside a remote session on a
/// shared server there is no "this computer" fallback: another user's client could be running on
/// the server, and its scanners must never show up in this person's list.
pub fn client_target(setting: &str, port: u16) -> Option<ClientTarget> {
    let (host, expect) = if !setting.trim().is_empty() {
        (setting.trim().to_string(), None)
    } else if let Some(name) = std::env::var("CLIENTNAME").ok().filter(|n| !n.trim().is_empty() && n != "Console") {
        (name.clone(), Some(name))
    } else if crate::scanner::in_remote_session() {
        return None;
    } else {
        ("127.0.0.1".to_string(), None)
    };
    let addr = if host.contains(':') && !host.starts_with('[') && host.matches(':').count() == 1 {
        host // already host:port
    } else {
        format!("{host}:{port}")
    };
    Some(ClientTarget { addr, expect })
}

/// Whether two computer names mean the same computer: no case, no domain, and Windows' 15-character
/// limit on the name a Remote Desktop session reports.
pub fn same_computer(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.trim().split('.').next().unwrap_or("").to_ascii_uppercase().chars().take(15).collect::<String>();
    let (a, b) = (norm(a), norm(b));
    !a.is_empty() && a == b
}

/// The client reached through the Remote Desktop connection itself (a dynamic virtual channel),
/// instead of over the network.
pub const RDP_ADDR: &str = "rdp";

/// A two-way byte stream to the client: a network connection or the Remote Desktop channel.
pub trait Conn: Read + Write + Send {
    fn split(&self) -> std::io::Result<Box<dyn Conn>>;
    fn set_timeout(&self, t: Option<Duration>);
    fn close(&self);
}

impl Conn for TcpStream {
    fn split(&self) -> std::io::Result<Box<dyn Conn>> {
        Ok(Box::new(self.try_clone()?))
    }
    fn set_timeout(&self, t: Option<Duration>) {
        let _ = self.set_read_timeout(t);
    }
    fn close(&self) {
        let _ = self.shutdown(std::net::Shutdown::Both);
    }
}

fn connect(addr: &str, timeout: Duration) -> Result<Box<dyn Conn>, String> {
    if addr == RDP_ADDR {
        #[cfg(windows)]
        return crate::rdpchan::open().map(|c| Box::new(c) as Box<dyn Conn>);
        #[cfg(not(windows))]
        return Err("The Remote Desktop channel only exists on a Windows server.".into());
    }
    connect_tcp(addr, timeout).map(|s| Box::new(s) as Box<dyn Conn>)
}

fn connect_tcp(addr: &str, timeout: Duration) -> Result<TcpStream, String> {
    let addrs = addr.to_socket_addrs().map_err(|e| format!("Client {addr} not found ({e})."))?;
    let mut last = format!("Client {addr} not found.");
    for a in addrs {
        match TcpStream::connect_timeout(&a, timeout) {
            Ok(s) => {
                let _ = s.set_nodelay(true);
                return Ok(s);
            }
            Err(e) => last = format!("Can't reach the client at {addr} ({e})."),
        }
    }
    Err(last)
}

fn send_line(w: &mut impl Write, v: &Value) -> std::io::Result<()> {
    let mut s = v.to_string();
    s.push('\n');
    w.write_all(s.as_bytes())?;
    w.flush()
}

fn read_line(r: &mut impl BufRead) -> Result<Value, String> {
    let mut line = String::new();
    let n = r.read_line(&mut line).map_err(|e| e.to_string())?;
    if n == 0 {
        return Err("The client closed the connection.".into());
    }
    serde_json::from_str(&line).map_err(|e| format!("Unreadable message from the client ({e})."))
}

// ---------------------------------------------------------------- server side

/// The scanners a client shares, ready to show in the scanner list. Empty when no client answers.
/// `expect` names the computer that must answer (refused otherwise, so a stale network name that
/// now points at someone else's computer is never used).
pub fn list_remote(addr: &str, expect: Option<&str>) -> Result<Vec<ScannerInfo>, String> {
    let stream = connect(addr, Duration::from_millis(1500))?;
    stream.set_timeout(Some(Duration::from_secs(10)));
    let mut w = stream.split().map_err(|e| e.to_string())?;
    send_line(&mut w, &json!({"type": "list"})).map_err(|e| e.to_string())?;
    let mut r = BufReader::new(stream);
    let v = read_line(&mut r)?;
    w.close();
    let computer = v["computer"].as_str().unwrap_or("client").to_string();
    if let Some(e) = expect {
        if !same_computer(e, &computer) {
            return Err(format!("{addr} answered as the computer {computer}, not your computer {e}, so its scanners weren't used."));
        }
    }
    let mut out = Vec::new();
    for s in v["list"].as_array().into_iter().flatten() {
        let (Some(name), Ok(inner)) = (s["name"].as_str(), serde_json::from_value::<Backend>(s["backend"].clone())) else { continue };
        out.push(ScannerInfo {
            name: if addr == RDP_ADDR { format!("{name} (on {computer}, via Remote Desktop)") } else { format!("{name} (on {computer})") },
            backend: Backend::Remote { addr: addr.to_string(), inner: Box::new(inner), computer: computer.clone() },
        });
    }
    Ok(out)
}

/// Runs a scan on the client and passes its progress and pages on as if it were a local scanner.
pub fn scan_remote(
    req: &ScanRequest,
    addr: &str,
    inner: &Backend,
    computer: &str,
    transfer: Transfer,
    cancel: &AtomicBool,
    tx: &Sender<ScanMsg>,
    ctx: &egui::Context,
) -> Result<(), String> {
    let stream = connect(addr, Duration::from_secs(3))?;
    stream.set_timeout(Some(Duration::from_millis(400)));
    let mut w = stream.split().map_err(|e| e.to_string())?;
    let mut local = req.clone();
    local.backend = inner.clone();
    send_line(&mut w, &json!({"type": "scan", "request": local, "transfer": transfer, "computer": computer})).map_err(|e| e.to_string())?;
    let mut r = BufReader::new(stream);
    let mut line = String::new();
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = send_line(&mut w, &json!({"type": "cancel"}));
            w.close();
            return Err("Scanning aborted.".into());
        }
        match r.read_line(&mut line) {
            Ok(0) => return Err("The client closed the connection during the scan.".into()),
            Ok(_) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => continue,
            Err(e) => return Err(format!("The connection to the client was lost ({e}).")),
        }
        let v: Value = serde_json::from_str(&line).map_err(|e| format!("Unreadable message from the client ({e})."))?;
        line.clear();
        match v["type"].as_str().unwrap_or("") {
            "progress" => {
                let _ = tx.send(ScanMsg::Progress(v["fraction"].as_f64().unwrap_or(0.0) as f32, v["text"].as_str().unwrap_or("").to_string()));
            }
            "page" => {
                let len = v["len"].as_u64().unwrap_or(0) as usize;
                let mut buf = vec![0u8; len];
                read_exact_patiently(&mut r, &mut buf, cancel)?;
                let img = decode_page(&v, buf)?;
                let dpi = v["dpi"].as_u64().unwrap_or(req.dpi as u64) as u32;
                let label = v["label"].as_str().unwrap_or("Page").to_string();
                let _ = tx.send(ScanMsg::Page(Page { img, dpi, label }));
            }
            "skipped" => {
                let _ = tx.send(ScanMsg::Skipped);
            }
            "done" => return Ok(()),
            "error" => return Err(v["message"].as_str().unwrap_or("The client could not scan.").to_string()),
            _ => {}
        }
        ctx.request_repaint();
    }
}

fn read_exact_patiently(r: &mut impl Read, buf: &mut [u8], cancel: &AtomicBool) -> Result<(), String> {
    let mut got = 0;
    while got < buf.len() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Scanning aborted.".into());
        }
        match r.read(&mut buf[got..]) {
            Ok(0) => return Err("The client closed the connection during a page.".into()),
            Ok(n) => got += n,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {}
            Err(e) => return Err(format!("The connection to the client was lost ({e}).")),
        }
    }
    Ok(())
}

fn decode_page(v: &Value, buf: Vec<u8>) -> Result<DynamicImage, String> {
    let bad = |_| "A page from the client could not be read.".to_string();
    match v["encoding"].as_str().unwrap_or("png") {
        "raw" => {
            let (w, h) = (v["width"].as_u64().unwrap_or(0) as u32, v["height"].as_u64().unwrap_or(0) as u32);
            if v["channels"].as_u64() == Some(1) {
                image::GrayImage::from_raw(w, h, buf).map(DynamicImage::ImageLuma8).ok_or_else(|| bad(()))
            } else {
                image::RgbImage::from_raw(w, h, buf).map(DynamicImage::ImageRgb8).ok_or_else(|| bad(()))
            }
        }
        _ => {
            let img = image::load_from_memory(&buf).map_err(|_| bad(()))?;
            // Keep grey and black/white pages one channel, as a local scan would.
            Ok(match img {
                DynamicImage::ImageLuma8(_) | DynamicImage::ImageRgb8(_) => img,
                DynamicImage::ImageLumaA8(_) | DynamicImage::ImageLuma16(_) => DynamicImage::ImageLuma8(img.to_luma8()),
                other => DynamicImage::ImageRgb8(other.to_rgb8()),
            })
        }
    }
}

// ---------------------------------------------------------------- client side

/// What the client window shows.
#[derive(Default)]
pub struct ClientState {
    pub listening: Option<String>,
    pub error: Option<String>,
    pub scanners: Vec<String>,
    pub events: Vec<String>,
    pub busy: bool,
}

impl ClientState {
    fn event(&mut self, s: String) {
        let stamp = chrono::Local::now().format("%H:%M:%S");
        self.events.push(format!("{stamp}  {s}"));
        if self.events.len() > 200 {
            self.events.remove(0);
        }
    }
}

/// Starts sharing this computer's scanners on `port`. Runs until the program ends.
pub fn serve(port: u16, state: Arc<Mutex<ClientState>>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let listener = match TcpListener::bind(("0.0.0.0", port)) {
            Ok(l) => l,
            Err(e) => {
                state.lock().unwrap().error = Some(format!("Port {port} is in use or blocked ({e}). Is another client already running?"));
                ctx.request_repaint();
                return;
            }
        };
        state.lock().unwrap().listening = Some(format!("{}:{port}", crate::model::computer_name()));
        let list: Vec<String> = local_scanners().into_iter().map(|s| s.name).collect();
        state.lock().unwrap().scanners = list;
        ctx.request_repaint();
        for conn in listener.incoming() {
            let Ok(stream) = conn else { continue };
            let state = state.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let peer = stream.peer_addr().map(|a| a.ip().to_string()).unwrap_or_else(|_| "?".into());
                if let Err(e) = handle(stream, &peer, &state, &ctx) {
                    state.lock().unwrap().event(format!("{peer}: {e}"));
                }
                state.lock().unwrap().busy = false;
                ctx.request_repaint();
            });
        }
    });
}

fn local_scanners() -> Vec<ScannerInfo> {
    scanner::list_scanners().into_iter().filter(|s| !matches!(s.backend, Backend::Remote { .. })).collect()
}

fn handle(stream: TcpStream, peer: &str, state: &Arc<Mutex<ClientState>>, ctx: &egui::Context) -> Result<(), String> {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let mut w = stream.try_clone().map_err(|e| e.to_string())?;
    let mut r = BufReader::new(stream);
    let v = read_line(&mut r)?;
    match v["type"].as_str().unwrap_or("") {
        "list" => {
            let scanners = local_scanners();
            let names: Vec<String> = scanners.iter().map(|s| s.name.clone()).collect();
            let list: Vec<Value> = scanners.iter().map(|s| json!({"name": s.name, "backend": s.backend})).collect();
            send_line(&mut w, &json!({"type": "scanners", "computer": crate::model::computer_name(), "list": list})).map_err(|e| e.to_string())?;
            let mut st = state.lock().unwrap();
            st.scanners = names;
            st.event(format!("{peer} looked up the scanners"));
            ctx.request_repaint();
            Ok(())
        }
        "scan" => {
            let req: ScanRequest = serde_json::from_value(v["request"].clone()).map_err(|e| format!("bad scan request ({e})"))?;
            if matches!(req.backend, Backend::Remote { .. }) {
                return Err("refused a scan that points at another computer".into());
            }
            // The scan was chosen from another computer's scanner list (the server reached this
            // one by mistake, e.g. a reused network name): refuse rather than scan here.
            let me = crate::model::computer_name();
            if let Some(want) = v["computer"].as_str().filter(|c| !c.is_empty()) {
                if !same_computer(want, &me) {
                    let msg = format!("This scan was meant for the computer {want}, but {me} answered. Refresh the scanner list.");
                    let _ = send_line(&mut w, &json!({"type": "error", "message": msg}));
                    return Err(format!("refused a scan meant for {want}"));
                }
            }
            let transfer: Transfer = serde_json::from_value(v["transfer"].clone()).unwrap_or_default();
            {
                let mut st = state.lock().unwrap();
                st.busy = true;
                st.event(format!("{peer} started a {} at {} dpi", if req.preview { "preview" } else { "scan" }, req.dpi));
            }
            ctx.request_repaint();
            // Watch for the server cancelling (a "cancel" line or a closed connection).
            let cancel = Arc::new(AtomicBool::new(false));
            {
                let cancel = cancel.clone();
                let _ = r.get_ref().set_read_timeout(None);
                std::thread::spawn(move || {
                    let mut l = String::new();
                    let _ = r.read_line(&mut l);
                    cancel.store(true, Ordering::Relaxed);
                });
            }
            let (tx, rx) = channel();
            let scan_started = std::time::Instant::now();
            scanner::start(req, cancel.clone(), tx, ctx.clone());
            let mut pages = 0;
            for msg in rx {
                let sent = match msg {
                    ScanMsg::Progress(f, t) => send_line(&mut w, &json!({"type": "progress", "fraction": f, "text": t})),
                    ScanMsg::Page(p) => {
                        pages += 1;
                        let t0 = std::time::Instant::now();
                        let r = send_page(&mut w, &p, transfer);
                        state.lock().unwrap().event(format!("{peer}: page {pages} sent in {:.1} s", t0.elapsed().as_secs_f32()));
                        ctx.request_repaint();
                        r
                    }
                    ScanMsg::Skipped => send_line(&mut w, &json!({"type": "skipped"})),
                    ScanMsg::Done => {
                        let r = send_line(&mut w, &json!({"type": "done"}));
                        state.lock().unwrap().event(format!("{peer}: sent {pages} page(s) in {:.0} s", scan_started.elapsed().as_secs_f32()));
                        let _ = r;
                        break;
                    }
                    ScanMsg::Error(e) => {
                        let r = send_line(&mut w, &json!({"type": "error", "message": e}));
                        state.lock().unwrap().event(format!("{peer}: {e}"));
                        let _ = r;
                        break;
                    }
                };
                if sent.is_err() {
                    cancel.store(true, Ordering::Relaxed);
                    state.lock().unwrap().event(format!("{peer}: the server went away; scan stopped"));
                    break;
                }
            }
            Ok(())
        }
        other => Err(format!("unknown request '{other}'")),
    }
}

fn send_page(w: &mut impl Write, p: &Page, t: Transfer) -> std::io::Result<()> {
    let (w_px, h_px) = (p.img.width(), p.img.height());
    let gray = matches!(p.img, DynamicImage::ImageLuma8(_));
    let bw = gray && p.img.as_luma8().map(|g| g.pixels().all(|px| px[0] == 0 || px[0] == 255)).unwrap_or(false);
    let (encoding, bytes): (&str, Vec<u8>) = if t.raw {
        ("raw", if gray { p.img.to_luma8().into_raw() } else { p.img.to_rgb8().into_raw() })
    } else if t.lossy && !bw {
        let mut buf = Vec::new();
        let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, t.jpeg_quality);
        let img = if gray { p.img.clone() } else { DynamicImage::ImageRgb8(p.img.to_rgb8()) };
        img.write_with_encoder(enc).map_err(std::io::Error::other)?;
        ("jpeg", buf)
    } else {
        use image::codecs::png::{CompressionType, FilterType, PngEncoder};
        let level = match t.zip_level {
            0..=2 => CompressionType::Fast,
            3..=6 => CompressionType::Default,
            _ => CompressionType::Best,
        };
        let mut buf = Vec::new();
        let img = if gray { p.img.clone() } else { DynamicImage::ImageRgb8(p.img.to_rgb8()) };
        img.write_with_encoder(PngEncoder::new_with_quality(&mut buf, level, FilterType::Adaptive)).map_err(std::io::Error::other)?;
        ("png", buf)
    };
    send_line(
        w,
        &json!({"type": "page", "len": bytes.len(), "encoding": encoding, "width": w_px, "height": h_px,
                "channels": if gray { 1 } else { 3 }, "dpi": p.dpi, "label": p.label}),
    )?;
    w.write_all(&bytes)?;
    w.flush()
}

// ---------------------------------------------------------------- client window

pub struct ClientApp {
    state: Arc<Mutex<ClientState>>,
    port: u16,
}

impl ClientApp {
    pub fn new(cc: &eframe::CreationContext<'_>, port: u16) -> Self {
        crate::ui_kit::apply_style(&cc.egui_ctx);
        let state = Arc::new(Mutex::new(ClientState::default()));
        serve(port, state.clone(), cc.egui_ctx.clone());
        // On Windows the client lives in the notification area: closing the window hides it.
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(RawWindowHandle::Win32(h)) = cc.window_handle().map(|w| w.as_raw()) {
                crate::tray::start(h.hwnd.get());
            }
        }
        ClientApp { state, port }
    }
}

impl eframe::App for ClientApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        use crate::ui_kit::*;
        use egui::{Frame, Margin, RichText};
        #[cfg(windows)]
        if ui.ctx().input(|i| i.viewport().close_requested()) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
            crate::tray::hide_window();
        }
        let st = self.state.lock().unwrap();
        egui::CentralPanel::default_margins().frame(Frame::new().fill(PANEL_BG).inner_margin(Margin::same(16))).show(ui, |ui| {
            ui.horizontal(|ui| {
                scanner_glyph(ui, 28.0);
                ui.label(RichText::new("ScanBridge client").size(20.0).strong().color(INK));
            });
            ui.add_space(10.0);
            card(ui, |ui| {
                if let Some(e) = &st.error {
                    ui.label(RichText::new(e).color(BAD));
                } else if let Some(addr) = &st.listening {
                    ui.label(RichText::new(if st.busy { "Scanning for the server…" } else { "Ready: the server can use this computer's scanners." }).color(if st.busy { ACCENT } else { GOOD }).strong());
                    ui.label(RichText::new(format!("This computer: {addr}")).color(MUTED));
                    if cfg!(windows) {
                        ui.label(
                            RichText::new("Closing this window keeps the client running: click the ScanBridge icon next to the clock (under ^ if hidden) to open it again; right-click it to quit.")
                                .color(MUTED)
                                .size(12.0),
                        );
                    }
                    ui.label(
                        RichText::new(format!(
                            "On the server, open Tools > Server Settings and enter this computer's name or address under Client computer (port {}), or leave it empty inside a Remote Desktop session from here.",
                            self.port
                        ))
                        .color(MUTED)
                        .size(12.0),
                    );
                } else {
                    ui.label("Starting…");
                }
            });
            ui.add_space(8.0);
            card(ui, |ui| {
                ui.label(RichText::new("Shared scanners").strong().color(INK));
                for s in &st.scanners {
                    ui.label(format!("•  {s}"));
                }
            });
            ui.add_space(8.0);
            card(ui, |ui| {
                ui.label(RichText::new("Activity").strong().color(INK));
                egui::ScrollArea::vertical().max_height(ui.available_height() - 8.0).stick_to_bottom(true).show(ui, |ui| {
                    if st.events.is_empty() {
                        ui.label(RichText::new("No requests yet.").color(MUTED));
                    }
                    for e in &st.events {
                        ui.label(RichText::new(e).monospace().size(12.0));
                    }
                });
            });
        });
    }
}
