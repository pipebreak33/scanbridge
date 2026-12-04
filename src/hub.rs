//! The scan server's meeting point for clients that dial in themselves.
//!
//! Some clients don't wait to be reached: they connect out to the scan server on TCP port
//! 47800 (the computer the user last opened with Remote Desktop, unless a name is set), say
//! hello with their computer name, user and scanners, and then answer `list` and `scan`
//! requests with one JSON object per line (pages as PNG in base64). Every user's ScanBridge
//! runs in that user's own session, so one shared hub on the server holds those connections
//! (`ScanBridge.exe --hub`, started with Windows by the server install). A session asks the
//! hub on 127.0.0.1:47802 for "the client of computer X" (its Remote Desktop CLIENTNAME), and
//! the hub passes the request on and the answers back.

use crate::scanner::{Backend, ScanMsg, ScanRequest, ScannerInfo};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Where clients dial in.
pub const CLIENT_PORT: u16 = 47800;
/// Where this server's own sessions ask the hub (this computer only).
pub const LOCAL_PORT: u16 = 47802;

struct Io {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
}

struct Client {
    computer: String,
    user: String,
    app: String,
    scanners: Mutex<Vec<String>>,
    io: Mutex<Io>,
    alive: AtomicBool,
}

type Clients = Arc<Mutex<Vec<Arc<Client>>>>;

fn send(w: &mut impl Write, v: &Value) -> std::io::Result<()> {
    let mut line = v.to_string();
    line.push('\n');
    w.write_all(line.as_bytes())?;
    w.flush()
}

fn read_json(r: &mut impl BufRead) -> std::io::Result<Value> {
    let mut line = String::new();
    if r.read_line(&mut line)? == 0 {
        return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "the connection was closed"));
    }
    serde_json::from_str(line.trim()).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default()
}

// ---------------------------------------------------------------- the hub

/// Runs the hub until the program ends. Fails when another hub already has the ports.
pub fn serve(client_port: u16, local_port: u16) -> Result<(), String> {
    let clients_l = TcpListener::bind(("0.0.0.0", client_port)).map_err(|e| format!("port {client_port}: {e}"))?;
    let local_l = TcpListener::bind(("127.0.0.1", local_port)).map_err(|e| format!("port {local_port}: {e}"))?;
    let clients: Clients = Arc::default();
    crate::model::log_line(false, &format!("Scan server hub: clients dial in on port {client_port}"));
    {
        let clients = clients.clone();
        std::thread::spawn(move || {
            for s in clients_l.incoming().flatten() {
                let clients = clients.clone();
                std::thread::spawn(move || {
                    let peer = s.peer_addr().map(|a| a.to_string()).unwrap_or_default();
                    if let Err(e) = welcome(s, &clients) {
                        crate::model::log_line(true, &format!("Hub: a client from {peer} didn't say hello: {e}"));
                    }
                });
            }
        });
    }
    {
        let clients = clients.clone();
        std::thread::spawn(move || {
            for s in local_l.incoming().flatten() {
                let clients = clients.clone();
                std::thread::spawn(move || {
                    let _ = answer_session(s, &clients);
                });
            }
        });
    }
    // Check idle clients now and then so a computer that went away is forgotten.
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(30));
        let list: Vec<Arc<Client>> = clients.lock().unwrap().clone();
        for c in list {
            let Ok(mut io) = c.io.try_lock() else { continue };
            if ask(&mut io, &json!({"type": "ping"}), "pong", Duration::from_secs(10)).is_err() {
                forget(&clients, &c);
            }
        }
    });
    Ok(())
}

/// Runs the hub in this program and waits forever (`ScanBridge.exe --hub`).
pub fn serve_forever() -> Result<(), String> {
    serve(CLIENT_PORT, LOCAL_PORT)?;
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

/// Starts the hub inside this program when no hub answers (a server installed before the hub
/// started with Windows). Clients find it within a few seconds.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn ensure_running() {
    if TcpStream::connect_timeout(&([127, 0, 0, 1], LOCAL_PORT).into(), Duration::from_millis(300)).is_err() {
        let _ = serve(CLIENT_PORT, LOCAL_PORT);
    }
}

fn welcome(s: TcpStream, clients: &Clients) -> std::io::Result<()> {
    s.set_nodelay(true).ok();
    s.set_read_timeout(Some(Duration::from_secs(15)))?;
    let writer = s.try_clone()?;
    let mut reader = BufReader::new(s);
    let hello = read_json(&mut reader)?;
    if hello["type"] != "hello" {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "expected hello"));
    }
    let c = Arc::new(Client {
        computer: hello["computer"].as_str().unwrap_or("").to_string(),
        user: hello["user"].as_str().unwrap_or("").to_string(),
        app: hello["app"].as_str().unwrap_or("").to_string(),
        scanners: Mutex::new(strings(&hello["scanners"])),
        io: Mutex::new(Io { reader, writer }),
        alive: AtomicBool::new(true),
    });
    crate::model::log_line(false, &format!("Hub: {} ({}) connected with {} scanner(s)", c.computer, c.user, c.scanners.lock().unwrap().len()));
    let mut all = clients.lock().unwrap();
    // A computer that reconnects replaces its old connection.
    for old in all.iter().filter(|o| crate::link::same_computer(&o.computer, &c.computer) && o.user.eq_ignore_ascii_case(&c.user)) {
        old.alive.store(false, Ordering::SeqCst);
    }
    all.retain(|o| o.alive.load(Ordering::SeqCst));
    all.push(c);
    Ok(())
}

fn forget(clients: &Clients, c: &Arc<Client>) {
    if c.alive.swap(false, Ordering::SeqCst) {
        crate::model::log_line(false, &format!("Hub: {} ({}) went away", c.computer, c.user));
    }
    let _ = c.io.lock().map(|io| io.writer.shutdown(std::net::Shutdown::Both));
    clients.lock().unwrap().retain(|o| !Arc::ptr_eq(o, c));
}

/// Sends `msg` and waits for an answer of type `want` (other lines are skipped).
fn ask(io: &mut Io, msg: &Value, want: &str, wait: Duration) -> std::io::Result<Value> {
    io.writer.set_read_timeout(Some(wait))?;
    send(&mut io.writer, msg)?;
    loop {
        let v = read_json(&mut io.reader)?;
        if v["type"] == want {
            return Ok(v);
        }
    }
}

/// The client for a session: same computer, the same user when the computer has several.
/// When no client has the session's computer name (a client that reports its name differently),
/// the only connected client of the same user name is taken.
fn find(clients: &Clients, computer: &str, user: &str) -> Option<Arc<Client>> {
    let all = clients.lock().unwrap();
    let alive: Vec<&Arc<Client>> = all.iter().filter(|c| c.alive.load(Ordering::SeqCst)).collect();
    let mut same: Vec<&Arc<Client>> = alive.iter().copied().filter(|c| crate::link::same_computer(&c.computer, computer)).collect();
    same.sort_by_key(|c| !c.user.eq_ignore_ascii_case(user));
    if let Some(c) = same.first() {
        return Some(Arc::clone(c));
    }
    let by_user: Vec<&Arc<Client>> = alive.into_iter().filter(|c| !user.is_empty() && c.user.eq_ignore_ascii_case(user)).collect();
    (by_user.len() == 1).then(|| Arc::clone(by_user[0]))
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn answer_session(s: TcpStream, clients: &Clients) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut out = s.try_clone()?;
    let mut reader = BufReader::new(s);
    let req = read_json(&mut reader)?;
    let computer = req["computer"].as_str().unwrap_or("");
    let user = req["user"].as_str().unwrap_or("");
    let Some(c) = find(clients, computer, user) else {
        let others: Vec<String> = clients.lock().unwrap().iter().map(|c| format!("{} ({})", c.computer, c.user)).collect();
        return send(&mut out, &json!({"type": "none", "connected": others}));
    };
    // A scan names the computer its scanner belongs to: it must be this session's own.
    if let Some(wanted) = req["for"].as_str() {
        if !crate::link::same_computer(wanted, &c.computer) {
            return send(&mut out, &json!({"type": "error", "message": format!("This scanner belongs to {wanted}, not to the computer this session was opened from.")}));
        }
    }
    let mut io = c.io.lock().unwrap();
    match req["type"].as_str() {
        Some("list") => match ask(&mut io, &json!({"type": "list"}), "scanners", Duration::from_secs(20)) {
            Ok(v) => {
                let list = strings(&v["scanners"]);
                *c.scanners.lock().unwrap() = list.clone();
                send(&mut out, &json!({"type": "scanners", "computer": c.computer, "user": c.user, "app": c.app, "scanners": list}))
            }
            Err(e) => {
                drop(io);
                forget(clients, &c);
                send(&mut out, &json!({"type": "error", "message": format!("{} didn't answer: {e}", c.computer)}))
            }
        },
        Some("scan") => {
            let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
            let ask_scan = json!({"type": "scan", "id": id, "scanner": req["scanner"], "options": req["options"]});
            // Scanning a stack of paper can take a while between pages.
            let result = io.writer.set_read_timeout(Some(Duration::from_secs(600))).and_then(|_| send(&mut io.writer, &ask_scan));
            if let Err(e) = result {
                drop(io);
                forget(clients, &c);
                return send(&mut out, &json!({"type": "error", "message": format!("{} can't be reached: {e}", c.computer)}));
            }
            let mut session_gone = false;
            loop {
                match read_json(&mut io.reader) {
                    Ok(v) if v["id"].as_u64() == Some(id) => {
                        let last = v["type"] == "done" || v["type"] == "error";
                        // The session may have cancelled; the client still finishes its scan.
                        if !session_gone && send(&mut out, &v).is_err() {
                            session_gone = true;
                        }
                        if last {
                            return Ok(());
                        }
                    }
                    Ok(_) => {}
                    Err(e) => {
                        drop(io);
                        forget(clients, &c);
                        return send(&mut out, &json!({"type": "error", "message": format!("{} stopped answering: {e}", c.computer)}));
                    }
                }
            }
        }
        _ => send(&mut out, &json!({"type": "error", "message": "unknown request"})),
    }
}

// ---------------------------------------------------------------- a session's side

/// Which computer this session belongs to: the one it was opened from (Remote Desktop's
/// CLIENTNAME), else this computer.
pub fn session_computer() -> String {
    std::env::var("CLIENTNAME").ok().filter(|n| !n.trim().is_empty() && n != "Console").unwrap_or_else(crate::model::computer_name)
}

fn session_user() -> String {
    std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default()
}

fn ask_hub(port: u16, req: &Value, wait: Duration) -> Result<(TcpStream, BufReader<TcpStream>), String> {
    let mut s = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(500)).map_err(|e| format!("the scan server hub isn't running ({e})"))?;
    s.set_read_timeout(Some(wait)).ok();
    send(&mut s, req).map_err(|e| e.to_string())?;
    let r = BufReader::new(s.try_clone().map_err(|e| e.to_string())?);
    Ok((s, r))
}

/// The scanners of this session's computer when its client has dialled in to the hub.
pub fn list(port: u16, computer: &str) -> Result<Vec<ScannerInfo>, String> {
    let (_s, mut r) = ask_hub(port, &json!({"type": "list", "computer": computer, "user": session_user()}), Duration::from_secs(25))?;
    let v = read_json(&mut r).map_err(|e| e.to_string())?;
    match v["type"].as_str() {
        Some("scanners") => {
            let from = v["computer"].as_str().unwrap_or(computer).to_string();
            Ok(strings(&v["scanners"])
                .into_iter()
                .map(|name| ScannerInfo { name: format!("{name} (on {from}, via the scan server)"), backend: Backend::Hub { scanner: name, computer: from.clone() } })
                .collect())
        }
        Some("none") => {
            let others = strings(&v["connected"]);
            Err(if others.is_empty() {
                format!("no client has connected to the scan server yet (this session comes from {computer})")
            } else {
                format!("no client from {computer} is connected (connected: {})", others.join(", "))
            })
        }
        _ => Err(v["message"].as_str().unwrap_or("the scan server hub gave no answer").to_string()),
    }
}

/// The scan options the dialling client understands. Image settings are applied here, as for
/// every other scanner, so the client scans plain colour or grey.
fn options(req: &ScanRequest) -> Value {
    let color = match req.mode {
        crate::model::ColorMode::Color => "Color",
        _ => "Gray",
    };
    let duplex = req.duplex && req.source == crate::model::DocSource::Feeder && !req.preview;
    json!({"color": color, "dpi": req.dpi, "paper": "Automatic", "side": if duplex { "Duplex" } else { "Simplex" },
           "brightness": 0, "contrast": 0, "threshold": 128, "gamma": 1.0, "format": "Pdf",
           "skip_blank": false, "auto_rotation": false, "continue_scan": false})
}

pub fn scan(port: u16, req: &ScanRequest, scanner: &str, computer: &str, cancel: &AtomicBool, tx: &Sender<ScanMsg>, ctx: &egui::Context) -> Result<(), String> {
    use base64::Engine as _;
    let ask = json!({"type": "scan", "computer": session_computer(), "user": session_user(), "for": computer, "scanner": scanner, "options": options(req)});
    let (s, mut r) = ask_hub(port, &ask, Duration::from_millis(500))?;
    let _ = tx.send(ScanMsg::Progress(0.05, format!("Scanning on {computer}...")));
    ctx.request_repaint();
    let mut pages = 0u32;
    // A page is one long line: what arrived before a pause is kept in `line`.
    let mut line = Vec::new();
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = s.shutdown(std::net::Shutdown::Both);
            return Err("Scanning aborted.".into());
        }
        match r.read_until(b'\n', &mut line) {
            Ok(0) => return Err("The scan server hub closed the connection.".into()),
            Ok(_) if line.ends_with(b"\n") => {}
            Ok(_) => continue,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => continue,
            Err(e) => return Err(format!("The scan server hub stopped answering: {e}")),
        }
        let v: Value = serde_json::from_slice(&std::mem::take(&mut line)).map_err(|e| format!("The scan server hub sent something unreadable: {e}"))?;
        match v["type"].as_str() {
            Some("page") => {
                let png = base64::engine::general_purpose::STANDARD.decode(v["png_base64"].as_str().unwrap_or("")).map_err(|e| format!("a page arrived damaged: {e}"))?;
                let img = image::load_from_memory(&png).map_err(|e| format!("a page arrived damaged: {e}"))?;
                let label = format!("Page {}", req.first_page_no + pages);
                pages += 1;
                crate::scanner::finish_page(img.to_rgb8(), req, label, tx);
                let _ = tx.send(ScanMsg::Progress(0.5, format!("{pages} page(s) from {computer}...")));
                ctx.request_repaint();
            }
            Some("done") => return Ok(()),
            Some("error") | Some("none") => return Err(v["message"].as_str().unwrap_or("the client couldn't scan").to_string()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging;

    /// Plays a dialling client: hello, then answers list and scan like the protocol says.
    fn fake_client(port: u16, computer: &'static str) {
        std::thread::spawn(move || {
            let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            let mut w = s.try_clone().unwrap();
            let mut r = BufReader::new(s);
            send(&mut w, &json!({"type": "hello", "version": 1, "app": "test", "computer": computer, "user": "anna", "scanners": ["Desk scanner"]})).unwrap();
            while let Ok(v) = read_json(&mut r) {
                match v["type"].as_str() {
                    Some("list") => send(&mut w, &json!({"type": "scanners", "scanners": ["Desk scanner", "Second"]})).unwrap(),
                    Some("ping") => send(&mut w, &json!({"type": "pong"})).unwrap(),
                    Some("scan") => {
                        use base64::Engine as _;
                        let mut png = Vec::new();
                        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(50, 70, image::Rgb([250, 250, 250])))
                            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                            .unwrap();
                        let b = base64::engine::general_purpose::STANDARD.encode(&png);
                        for i in 0..2 {
                            send(&mut w, &json!({"type": "page", "id": v["id"], "index": i, "dpi": 100, "width": 50, "height": 70, "png_base64": b})).unwrap();
                        }
                        send(&mut w, &json!({"type": "done", "id": v["id"], "pages": 2})).unwrap();
                    }
                    _ => {}
                }
            }
        });
    }

    #[test]
    fn a_dialling_client_scans_for_its_own_session_only() {
        let (cp, lp) = (47810, 47812);
        serve(cp, lp).unwrap();
        let me = session_computer();
        let leaked: &'static str = Box::leak(me.clone().into_boxed_str());
        fake_client(cp, leaked);
        fake_client(cp, "SOMEONE-ELSES-PC");
        std::thread::sleep(Duration::from_millis(400));

        let found = list(lp, &me).unwrap();
        assert_eq!(found.len(), 2);
        assert!(found[0].name.starts_with("Desk scanner (on "));
        assert!(list(lp, "NOBODY-HERE").unwrap_err().contains("no client"));

        let req = ScanRequest {
            backend: found[0].backend.clone(),
            dpi: 100,
            mode: crate::model::ColorMode::Gray,
            page_w_mm: 210.0,
            page_h_mm: 297.0,
            source: crate::model::DocSource::Feeder,
            duplex: false,
            scanner_ui: false,
            adjust: imaging::Adjust { brightness: 0, auto_brightness: false, contrast: 0, threshold: 128, auto_threshold: true, invert: false, mode: crate::model::ColorMode::Gray },
            region: imaging::Region::full(),
            skip_if_blank: false,
            preview: false,
            first_page_no: 1,
            transfer: Default::default(),
        };
        let (tx, rx) = std::sync::mpsc::channel();
        scan(lp, &req, "Desk scanner", &me, &AtomicBool::new(false), &tx, &egui::Context::default()).unwrap();
        drop(tx);
        let pages = rx.into_iter().filter(|m| matches!(m, ScanMsg::Page(_))).count();
        assert_eq!(pages, 2);
        // A scanner of another computer is refused in this session.
        let (tx, _rx) = std::sync::mpsc::channel();
        assert!(scan(lp, &req, "Desk scanner", "SOMEONE-ELSES-PC", &AtomicBool::new(false), &tx, &egui::Context::default()).is_err());
    }
}
