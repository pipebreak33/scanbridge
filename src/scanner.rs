//! Finding scanners and running a scan in the background.
//!
//! * Windows: real scanners through Windows Image Acquisition (WIA), driven by a small PowerShell script.
//! * macOS / Linux: real scanners through SANE's `scanimage` when it is installed.
//! * Everywhere: a built-in test scanner that produces a sample page.

use crate::imaging::{self, Adjust, Page, Region};
use crate::model::{ColorMode, DocSource};
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;

pub const SAMPLE_SCANNER: &str = "Test scanner (sample page)";

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Backend {
    Sample,
    Wia(String),
    Sane(String),
    /// A scanner shared by the client program on the person's own computer.
    /// `computer` is the name that computer gave when its scanners were listed; a scan is only
    /// carried out by a client with that name, so a scan never lands on someone else's computer.
    Remote {
        addr: String,
        inner: Box<Backend>,
        #[serde(default)]
        computer: String,
    },
    /// A scanner of a client that dialled in to this server's hub (see hub.rs).
    Hub { scanner: String, computer: String },
}

#[derive(Clone, Debug)]
pub struct ScannerInfo {
    pub name: String,
    pub backend: Backend,
}

/// Whether the built-in test scanner is listed (Tools > Options > Show the test scanner; always
/// in tests). Hidden by default: people only see their real scanners.
static SHOW_TEST: AtomicBool = AtomicBool::new(false);

pub fn set_show_test(on: bool) {
    SHOW_TEST.store(on, Ordering::Relaxed);
}

pub fn show_test() -> bool {
    SHOW_TEST.load(Ordering::Relaxed)
}

/// Shown in the scanner list when no scanner is found and the test scanner is hidden.
pub const NO_SCANNER: &str = "No scanner found";

pub fn sample_scanner() -> ScannerInfo {
    ScannerInfo { name: SAMPLE_SCANNER.into(), backend: Backend::Sample }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct ScanRequest {
    pub backend: Backend,
    pub dpi: u32,
    pub mode: ColorMode,
    pub page_w_mm: f32,
    pub page_h_mm: f32,
    pub source: DocSource,
    pub duplex: bool,
    pub scanner_ui: bool,
    pub adjust: Adjust,
    pub region: Region,
    pub skip_if_blank: bool,
    pub preview: bool,
    pub first_page_no: u32,
    /// How a client sends pages back (only used for client scanners).
    #[serde(default)]
    pub transfer: crate::link::Transfer,
}

pub enum ScanMsg {
    Progress(f32, String),
    Page(Page),
    Skipped,
    Done,
    Error(String),
}

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

const WIA_SCRIPT: &str = r#"param([string]$Mode='list',[string]$DeviceId='',[int]$Dpi=200,[int]$Intent=1,[int]$WidthPx=0,[int]$HeightPx=0,[int]$Source=2,[int]$ShowUI=0,[string]$OutDir='.',[int]$Single=0)
$ErrorActionPreference = 'Stop'
$png = '{B96B3CAF-0728-11D3-9D7B-0000F81EF32E}'
# Plain bitmaps come straight from the scanner; asking for PNG makes Windows compress every page first.
$bmp = '{B96B3CAB-0728-11D3-9D7B-0000F81EF32E}'
try { $dm = New-Object -ComObject WIA.DeviceManager } catch { [Console]::Error.WriteLine('Windows Image Acquisition is not available.'); exit 5 }
if ($Mode -eq 'list') {
  foreach ($d in $dm.DeviceInfos) { if ($d.Type -eq 1) { "DEV`t" + $d.DeviceID + "`t" + $d.Properties.Item('Name').Value } }
  exit 0
}
function SetProp($props, $id, $val) { foreach ($p in $props) { if ($p.PropertyID -eq $id) { try { $p.Value = $val } catch {} } } }
if ($ShowUI -eq 1) {
  $cd = New-Object -ComObject WIA.CommonDialog
  $img = $cd.ShowAcquireImage(1, 0, 0, $bmp, $false, $true, $false)
  if ($img -eq $null) { [Console]::Error.WriteLine('Scanning aborted.'); exit 4 }
  $path = Join-Path $OutDir 'page1.img'
  if (Test-Path $path) { Remove-Item $path }
  $img.SaveFile($path); "PAGE`t" + $path
  exit 0
}
function GetProp($props, $id) { foreach ($p in $props) { if ($p.PropertyID -eq $id) { try { return $p.Value } catch {} } }; return $null }
# Plain words for the scanner's own error codes.
function Explain($e) {
  $h = $e.Exception.HResult
  if ($e.Exception.InnerException) { $h = $e.Exception.InnerException.HResult }
  $code = '0x{0:X8}' -f $h
  $words = switch ($code) {
    '0x80210002' { 'The paper is jammed in the scanner.' }
    '0x80210003' { 'There is no paper in the scanner. Put the paper in and scan again.' }
    '0x80210004' { 'There is a problem with the paper in the scanner.' }
    '0x80210005' { 'The scanner is offline. Check that it is switched on and connected.' }
    '0x80210006' { 'The scanner is busy (another program may be using it). Close other scanning programs and try again.' }
    '0x80210007' { 'The scanner is warming up. Try again in a moment.' }
    '0x80210008' { 'The scanner needs attention (check its display or buttons).' }
    '0x8021000A' { 'The computer cannot talk to the scanner. Check the cable and that it is switched on.' }
    '0x8021000C' { 'The scanner did not accept these settings.' }
    '0x8021000D' { 'The scanner is locked.' }
    '0x80210015' { 'The scanner is not connected.' }
    '0x80210016' { 'The scanner cover is open.' }
    '0x80210017' { 'The scanner lamp is off.' }
    default { '' }
  }
  if ($words) { return ($words + ' (' + $code + ')') }
  return ($e.Exception.Message + ' (' + $code + ')')
}
$step = 'connecting to the scanner'
try {
  $info = $null
  foreach ($d in $dm.DeviceInfos) { if ($d.DeviceID -eq $DeviceId) { $info = $d } }
  if ($info -eq $null) { [Console]::Error.WriteLine('The scanner was not found on this computer. Check that it is switched on and connected.'); exit 2 }
  $dev = $info.Connect()
  # What the scanner has: 1 = document feeder, 2 = glass (flatbed), 4 = both sides.
  $caps = GetProp $dev.Properties 3086
  if ($caps -ne $null) {
    if ($Source -eq 2 -and -not ($caps -band 2) -and ($caps -band 1)) { $Source = 1 }   # no glass: use the feeder
    if ($Source -ne 2 -and -not ($caps -band 1) -and ($caps -band 2)) { $Source = 2 }   # no feeder: use the glass
    if (($Source -band 4) -and -not ($caps -band 4)) { $Source = 1 }                   # no two-sided scanning
  }
  [Console]::Out.WriteLine('SOURCE' + "`t" + $Source)
  if ($Source -ne 2) { SetProp $dev.Properties 3088 $Source } elseif ($caps -ne $null) { SetProp $dev.Properties 3088 2 }
  $step = 'preparing the scan'
  $item = $dev.Items.Item(1)
  SetProp $item.Properties 6146 $Intent
  SetProp $item.Properties 6147 $Dpi
  SetProp $item.Properties 6148 $Dpi
  if ($WidthPx -gt 0) { SetProp $item.Properties 6151 $WidthPx; SetProp $item.Properties 6152 $HeightPx }
  $fmt = $png
  try { foreach ($f in $item.Formats) { if ($f -eq $bmp) { $fmt = $bmp } } } catch {}
  $step = 'scanning'
  $n = 0
  while ($true) {
    try { $img = $item.Transfer($fmt) } catch {
      if ($n -gt 0) { break }
      [Console]::Error.WriteLine((Explain $_)); exit 3
    }
    $n++
    $path = Join-Path $OutDir ("page" + $n + ".img")
    if (Test-Path $path) { Remove-Item $path }
    $img.SaveFile($path)
    "PAGE`t" + $path
    if ($Source -eq 2 -or $Single -eq 1) { break }
  }
} catch {
  [Console]::Error.WriteLine('Error while ' + $step + ': ' + (Explain $_)); exit 3
}
exit 0
"#;

fn script_path() -> std::path::PathBuf {
    let p = std::env::temp_dir().join("scanbridge_wia.ps1");
    let _ = std::fs::write(&p, WIA_SCRIPT);
    p
}

fn powershell(args: &[String]) -> Command {
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"]);
    cmd.arg(script_path());
    cmd.args(args);
    hidden(&mut cmd);
    cmd
}

/// Every scanner this computer can reach. Slow on Windows (a second or two), so call it off the UI thread.
pub fn list_scanners() -> Vec<ScannerInfo> {
    let mut out = Vec::new();
    if cfg!(windows) {
        if let Ok(o) = powershell(&["-Mode".into(), "list".into()]).output() {
            for line in String::from_utf8_lossy(&o.stdout).lines() {
                let parts: Vec<&str> = line.trim_end().split('\t').collect();
                if parts.len() >= 3 && parts[0] == "DEV" {
                    out.push(ScannerInfo { name: parts[2].to_string(), backend: Backend::Wia(parts[1].to_string()) });
                }
            }
        }
    } else if let Ok(o) = hidden(Command::new("scanimage").arg("-f").arg("%d\t%v %m%n")).output() {
        for line in String::from_utf8_lossy(&o.stdout).lines() {
            if let Some((dev, name)) = line.split_once('\t') {
                out.push(ScannerInfo { name: name.trim().to_string(), backend: Backend::Sane(dev.to_string()) });
            }
        }
    }
    if show_test() {
        out.push(sample_scanner());
    }
    out
}

/// Starts a scan on its own thread; results come back through `tx`.
pub fn start(req: ScanRequest, cancel: Arc<AtomicBool>, tx: Sender<ScanMsg>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let result = match &req.backend {
            Backend::Sample => scan_sample(&req, &cancel, &tx, &ctx),
            Backend::Wia(id) => scan_external(&req, &cancel, &tx, &ctx, Some(id.clone()), None),
            Backend::Sane(dev) => scan_external(&req, &cancel, &tx, &ctx, None, Some(dev.clone())),
            Backend::Remote { addr, inner, computer } => crate::link::scan_remote(&req, addr, inner, computer, req.transfer, &cancel, &tx, &ctx),
            Backend::Hub { scanner, computer } => crate::hub::scan(crate::hub::LOCAL_PORT, &req, scanner, computer, &cancel, &tx, &ctx),
        };
        let _ = match result {
            Ok(()) => tx.send(ScanMsg::Done),
            Err(e) => tx.send(ScanMsg::Error(e)),
        };
        ctx.request_repaint();
    });
}

/// Turns a raw picture into a finished page: crop to the chosen region, apply the image settings,
/// drop it when it is blank and "Skip if blank" is on.
pub(crate) fn finish_page(raw: image::RgbImage, req: &ScanRequest, label: String, tx: &Sender<ScanMsg>) {
    let raw = if req.preview {
        raw
    } else {
        imaging::crop(&image::DynamicImage::ImageRgb8(raw), req.region).to_rgb8()
    };
    let img = imaging::process(&raw, &req.adjust);
    if req.skip_if_blank && !req.preview && imaging::is_blank(&img) {
        let _ = tx.send(ScanMsg::Skipped);
        return;
    }
    let _ = tx.send(ScanMsg::Page(Page { img, dpi: req.dpi, label }));
}

fn scan_sample(req: &ScanRequest, cancel: &AtomicBool, tx: &Sender<ScanMsg>, ctx: &egui::Context) -> Result<(), String> {
    let w = imaging::mm_to_px(req.page_w_mm, req.dpi);
    let h = imaging::mm_to_px(req.page_h_mm, req.dpi);
    let sheets = if req.source == DocSource::Feeder && !req.preview { 3 } else { 1 };
    let sides = if req.duplex && req.source == DocSource::Feeder && !req.preview { 2 } else { 1 };
    let total = (sheets * sides) as f32;
    let mut done = 0.0;
    for sheet in 0..sheets {
        for side in 0..sides {
            let steps = 12;
            for s in 0..steps {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Scanning aborted.".into());
                }
                let frac = (done + s as f32 / steps as f32) / total;
                let _ = tx.send(ScanMsg::Progress(frac, if req.preview { "Preview".into() } else { "Scanning, please wait...".into() }));
                ctx.request_repaint();
                std::thread::sleep(Duration::from_millis(if req.preview { 15 } else { 45 }));
            }
            let page_no = req.first_page_no + sheet as u32;
            // Sheet 2 is printed on both sides; the others have empty backs.
            let back_blank = side == 1 && sheet != 1;
            let raw = imaging::sample_page(w, h, page_no, back_blank);
            let label = if sides == 2 {
                format!("Sheet {} {}", page_no, if side == 0 { "front" } else { "back" })
            } else {
                format!("Page {}", page_no)
            };
            finish_page(raw, req, label, tx);
            done += 1.0;
            ctx.request_repaint();
        }
    }
    Ok(())
}

fn scan_external(
    req: &ScanRequest,
    cancel: &AtomicBool,
    tx: &Sender<ScanMsg>,
    ctx: &egui::Context,
    wia: Option<String>,
    sane: Option<String>,
) -> Result<(), String> {
    let out_dir = std::env::temp_dir().join(format!("scanbridge_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out_dir);
    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    let feeder = req.source == DocSource::Feeder && !req.preview;
    let mut cmd = if let Some(id) = wia {
        let intent = if req.mode == ColorMode::Color { 1 } else { 2 };
        let source = if feeder { if req.duplex { 5 } else { 1 } } else { 2 };
        powershell(&[
            "-Mode".into(), "scan".into(),
            "-DeviceId".into(), id,
            "-Dpi".into(), req.dpi.to_string(),
            "-Intent".into(), intent.to_string(),
            "-WidthPx".into(), imaging::mm_to_px(req.page_w_mm, req.dpi).to_string(),
            "-HeightPx".into(), imaging::mm_to_px(req.page_h_mm, req.dpi).to_string(),
            "-Source".into(), source.to_string(),
            "-ShowUI".into(), if req.scanner_ui && !req.preview { "1".into() } else { "0".into() },
            "-OutDir".into(), out_dir.to_string_lossy().into_owned(),
            "-Single".into(), if req.preview { "1".into() } else { "0".into() },
        ])
    } else {
        let dev = sane.unwrap_or_default();
        let mut c = Command::new("scanimage");
        c.arg("-d").arg(&dev)
            .arg("--resolution").arg(req.dpi.to_string())
            .arg("--mode").arg(if req.mode == ColorMode::Color { "Color" } else { "Gray" })
            .arg("-x").arg(format!("{}", req.page_w_mm))
            .arg("-y").arg(format!("{}", req.page_h_mm))
            .arg("--format=png");
        if feeder {
            c.arg("--source").arg(if req.duplex { "ADF Duplex" } else { "ADF" });
        }
        c.arg(format!("--batch={}", out_dir.join("page%d.img").to_string_lossy()));
        c.arg("--batch-print");
        hidden(&mut c);
        c
    };
    let _ = tx.send(ScanMsg::Progress(0.05, "Scanning, please wait...".into()));
    ctx.request_repaint();
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start the scanner helper: {e}"))?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let err_thread = std::thread::spawn(move || {
        let mut s = String::new();
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            s.push_str(&line);
            s.push('\n');
        }
        s
    });
    let (line_tx, line_rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = line_tx.send(line);
        }
    });
    let mut n = 0u32;
    let started = std::time::Instant::now();
    let mut last = 0.0f32;
    let mut handle_line = |line: String| {
        let path = if let Some(p) = line.strip_prefix("PAGE\t") { p.to_string() } else if line.ends_with(".img") { line.trim().to_string() } else { return };
        let _ = tx.send(ScanMsg::Progress(0.5, "Transferring data".into()));
        let at = started.elapsed().as_secs_f32();
        let t0 = std::time::Instant::now();
        match std::fs::read(&path).ok().and_then(|b| image::load_from_memory(&b).ok()) {
            Some(img) => {
                n += 1;
                let load = t0.elapsed().as_secs_f32();
                finish_page(img.to_rgb8(), req, format!("Page {}", req.first_page_no + n - 1), tx);
                // Where the time goes, so a slow scan can be traced to the scanner or to this computer.
                crate::model::log_line(
                    true,
                    &format!(
                        "Scan timing: page {n} came from the scanner after {at:.1} s ({:.1} s for this page), read in {load:.2} s, ready in {:.2} s",
                        at - last,
                        t0.elapsed().as_secs_f32()
                    ),
                );
                last = at;
            }
            None => {
                let _ = tx.send(ScanMsg::Error("Error loading image.".into()));
            }
        }
        ctx.request_repaint();
    };
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Scanning aborted.".into());
        }
        match line_rx.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => handle_line(line),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if let Ok(Some(_)) = child.try_wait() {
                    while let Ok(line) = line_rx.recv_timeout(Duration::from_millis(200)) {
                        handle_line(line);
                    }
                    break;
                }
            }
            Err(_) => {
                let _ = child.wait();
                break;
            }
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let err = err_thread.join().unwrap_or_default();
    let _ = std::fs::remove_dir_all(&out_dir);
    if n == 0 && !status.success() {
        let msg = err.trim();
        crate::model::log_line(true, &format!("Scanner helper ended with {status}: {msg}"));
        return Err(if msg.is_empty() {
            format!("The scanner didn't answer ({status}). Check that it is switched on, connected and has paper, then try again.")
        } else {
            msg.to_string()
        });
    }
    if n == 0 && !req.preview {
        return Err("The scanner returned no pages. Put the paper in the scanner and try again.".into());
    }
    Ok(())
}

/// Who is signed in to this computer (remote desktop sessions on Windows, terminal logins elsewhere).
#[derive(Clone, Debug)]
pub struct Session {
    pub user: String,
    pub session: String,
    pub state: String,
    pub logon: String,
    pub remote: bool,
}

pub fn connected_sessions() -> Vec<Session> {
    let mut out = Vec::new();
    if cfg!(windows) {
        if let Ok(o) = hidden(Command::new("query").arg("user")).output() {
            let text = String::from_utf8_lossy(&o.stdout).to_string();
            for line in text.lines().skip(1) {
                let line = line.trim_start_matches('>');
                let cols: Vec<&str> = line.split_whitespace().collect();
                if cols.len() < 4 {
                    continue;
                }
                // Columns: USERNAME SESSIONNAME ID STATE IDLE LOGON-TIME; a disconnected session has no SESSIONNAME.
                let has_session = cols.get(2).map(|c| c.parse::<u32>().is_ok()).unwrap_or(false);
                let (session, state, rest) = if has_session {
                    (cols[1].to_string(), cols[3].to_string(), &cols[5.min(cols.len())..])
                } else {
                    ("-".to_string(), cols[2].to_string(), &cols[4.min(cols.len())..])
                };
                out.push(Session {
                    user: cols[0].to_string(),
                    remote: session.to_ascii_lowercase().starts_with("rdp"),
                    session,
                    state,
                    logon: rest.join(" "),
                });
            }
        }
        if out.is_empty() {
            let sess = std::env::var("SESSIONNAME").unwrap_or_else(|_| "Console".into());
            out.push(Session {
                user: crate::model::user_name(),
                remote: sess.to_ascii_lowercase().starts_with("rdp"),
                session: sess,
                state: "Active".into(),
                logon: String::new(),
            });
        }
    } else if let Ok(o) = Command::new("who").output() {
        for line in String::from_utf8_lossy(&o.stdout).lines() {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() >= 2 {
                let remote = line.contains('(') && !line.contains("(:");
                out.push(Session {
                    user: cols[0].into(),
                    session: cols[1].into(),
                    state: "Active".into(),
                    logon: cols[2..].join(" "),
                    remote,
                });
            }
        }
    }
    out
}

/// True when this program runs inside a remote desktop session.
pub fn in_remote_session() -> bool {
    std::env::var("SESSIONNAME").map(|s| s.to_ascii_lowercase().starts_with("rdp")).unwrap_or(false)
        || std::env::var("SSH_CONNECTION").is_ok()
}
