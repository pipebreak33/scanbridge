//! The window: scan panel, preview with region selection, documents list, menus and dialogs.

use crate::dialogs::PendingLog;
use crate::export;
use crate::i18n::tr;
use crate::imaging::{self, Adjust, Page, Region};
use crate::model::*;
use crate::scanner::{self, ScanMsg, ScanRequest, ScannerInfo, Session};
use crate::ui_kit::*;
use egui::{Color32, CornerRadius, Frame, Margin, Pos2, Rect, RichText, Sense, Stroke, TextureHandle, Vec2};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub const VERSION: &str = "1.0.0";

pub struct Job {
    rx: Receiver<ScanMsg>,
    pub cancel: Arc<AtomicBool>,
    progress: f32,
    pub text: String,
    preview: bool,
    got: usize,
    skipped: usize,
    auto_save: bool,
}

struct Shot {
    path: PathBuf,
    frames: u32,
    requested: bool,
    result: Arc<Mutex<Option<Arc<egui::ColorImage>>>>,
}

#[derive(PartialEq, Clone, Copy)]
pub enum ServerTab {
    General,
    Advanced,
    Language,
}

pub struct ScanApp {
    pub options: Options,
    pub server: ServerSettings,
    pub profiles: Vec<Profile>,
    pub cur: usize,
    profiles_saved: Vec<Profile>,

    pub scanners: Vec<ScannerInfo>,
    pub scanner_rx: Option<Receiver<(Vec<ScannerInfo>, Option<String>)>>,
    /// Why the person's own computer's scanners are missing, when they are.
    pub client_note: Option<String>,
    last_scanner_refresh: Instant,

    pub pages: Vec<Page>,
    textures: Vec<TextureHandle>,
    pub selected: Option<usize>,
    preview: Option<(Page, TextureHandle)>,
    show_preview: bool,
    pub region: Region,
    drag_from: Option<Pos2>,

    pub job: Option<Job>,
    status: String,
    status_kind: u8, // 0 info, 1 ok, 2 error
    last_saved: Option<PathBuf>,

    pub show_options: bool,
    pub options_edit: Options,
    pub show_server: bool,
    pub server_edit: ServerSettings,
    pub server_tab: ServerTab,
    pub show_users: bool,
    pub sessions: Vec<Session>,
    pub show_about: bool,
    pub show_install: bool,
    /// A running install: its answer arrives here.
    pub install_job: Option<Arc<Mutex<Option<Result<String, String>>>>>,
    pub show_help: bool,
    pub new_profile: Option<String>,
    pub new_profile_error: String,
    pub confirm_delete: bool,
    pub ask_more: bool,
    pub message: Option<(String, String)>,
    pub pending_log: Option<PendingLog>,

    remote_session: bool,
    shot: Option<Shot>,
    applied_top_most: Option<bool>,
    /// Started by a scanner driver with `/datasource`: pages go back to it, not to files.
    handoff: bool,
    /// The scanning program asked for no scanner window: 1 waits for the scanner list, 2 scans,
    /// 3 done (pages sent or nothing to send).
    handoff_auto: u8,
    /// Started by a scanning program: a small window with one Scan button (until "More settings").
    simple: bool,
    /// The Scan button of the small window was clicked: send the pages once the scan is done.
    simple_scan: bool,
}

impl ScanApp {
    pub fn new(cc: &eframe::CreationContext<'_>, screenshot: Option<PathBuf>) -> Self {
        apply_style(&cc.egui_ctx);
        let (options, ok1) = load_options();
        scanner::set_show_test(options.show_test_scanner || std::env::args().any(|a| a == "--demo"));
        let (server, ok2) = load_server();
        let (profiles, ok3) = load_profiles();
        let cur = profiles.iter().position(|p| p.profile_name == options.last_profile).unwrap_or(0);
        let mut app = ScanApp {
            options_edit: options.clone(),
            server_edit: server.clone(),
            profiles_saved: profiles.clone(),
            options,
            server,
            profiles,
            cur,
            scanners: Vec::new(),
            scanner_rx: None,
            client_note: None,
            last_scanner_refresh: Instant::now(),
            pages: Vec::new(),
            textures: Vec::new(),
            selected: None,
            preview: None,
            show_preview: true,
            region: Region::full(),
            drag_from: None,
            job: None,
            status: String::new(),
            status_kind: 0,
            last_saved: None,
            show_options: false,
            show_server: false,
            server_tab: ServerTab::General,
            show_users: false,
            sessions: Vec::new(),
            show_about: false,
            show_install: false,
            install_job: None,
            show_help: false,
            new_profile: None,
            new_profile_error: String::new(),
            confirm_delete: false,
            ask_more: false,
            message: None,
            pending_log: None,
            remote_session: scanner::in_remote_session(),
            shot: screenshot.map(|path| Shot { path, frames: 0, requested: false, result: Arc::new(Mutex::new(None)) }),
            applied_top_most: None,
            handoff: crate::handoff::requested(),
            handoff_auto: if crate::handoff::requested() && crate::handoff::automatic() { 1 } else { 0 },
            simple: crate::handoff::requested(),
            simple_scan: false,
        };
        if !(ok1 && ok2 && ok3) {
            app.message = Some(("Settings".into(), "Invalid configuration, default values will be used.".into()));
        }
        app.status = app.t("Click Preview for a quick look, or Scan to start.").to_string();
        if app.handoff {
            let cur = app.cur;
            let n = crate::handoff::apply_params(&mut app.profiles[cur]);
            app.log(&format!("Started by a scanner driver; {n} settings taken from param.ini"));
        }
        app.refresh_scanners(&cc.egui_ctx);
        if std::env::args().any(|a| a == "--demo") {
            app.load_demo(&cc.egui_ctx);
        }
        app.log("Program started");
        app
    }

    /// Fills the window with a preview and two scanned test pages (for trying the app and for checks).
    fn load_demo(&mut self, ctx: &egui::Context) {
        let size = PAGE_SIZES[0];
        let adj = Adjust { brightness: 0, auto_brightness: false, contrast: 0, threshold: 128, auto_threshold: true, invert: false, mode: ColorMode::Color };
        for (i, dpi) in [(0u32, 75u32), (1, 100), (2, 100)] {
            let raw = imaging::sample_page(imaging::mm_to_px(size.w_mm, dpi), imaging::mm_to_px(size.h_mm, dpi), i.max(1), false);
            let page = Page { img: imaging::process(&raw, &adj), dpi, label: format!("Page {}", i.max(1)) };
            let tex = ctx.load_texture(format!("demo-{i}"), imaging::to_color_image(&page.img, 1600), egui::TextureOptions::LINEAR);
            if i == 0 {
                self.preview = Some((page, tex));
            } else {
                self.pages.push(page);
                self.textures.push(tex);
            }
        }
        self.selected = Some(0);
        self.show_preview = true;
        self.region = Region { x0: 0.06, y0: 0.44, x1: 0.94, y1: 0.74 };
    }

    pub fn t<'a>(&self, s: &'a str) -> &'a str {
        tr(&self.server.language, s)
    }

    pub fn log(&self, msg: &str) {
        log_line(self.options.logging || self.server.do_log, msg);
    }

    pub fn profile(&self) -> &Profile {
        &self.profiles[self.cur]
    }

    pub fn refresh_scanners(&mut self, ctx: &egui::Context) {
        if self.scanner_rx.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        // Client scanners: asked from the client program on the person's own computer while
        // dynamic redirection is on. "Use client scanners only" hides this computer's own
        // scanners whenever a client answers.
        // Each user's copy on a shared server runs in that user's own session, and both the Remote
        // Desktop channel and CLIENTNAME belong to that session, so every user only ever sees
        // the scanners of the computer they connected from.
        let enabled = self.server.enabled;
        let port = self.server.client_port;
        let client = enabled.then(|| crate::link::client_target(&self.server.client_address, self.server.client_port)).flatten();
        let client_only = self.server.prox_usage == 1;
        // Only worth a note when a client is expected: inside a remote session (desktop or
        // RemoteApp) or when a client computer was entered.
        let expect_client = scanner::in_remote_session() || !self.server.client_address.trim().is_empty();
        // Inside a Remote Desktop session (desktop or RemoteApp) on Windows, ask through the
        // Remote Desktop connection first: that works from anywhere the session works.
        let try_rdp = cfg!(windows) && scanner::in_remote_session();
        std::thread::spawn(move || {
            // Every way to the person's computer that was tried, and why it gave nothing.
            let mut tried: Vec<String> = Vec::new();
            let mut found = None;
            if enabled && try_rdp {
                match crate::link::list_remote(crate::link::RDP_ADDR, None) {
                    Ok(l) if !l.is_empty() => found = Some(l),
                    Ok(_) => tried.push("Remote Desktop connection: your computer has no scanners shared".into()),
                    Err(e) => tried.push(format!("Remote Desktop connection: {e}")),
                }
            }
            // A client that dialled in to this server's hub by itself (port 47800).
            if enabled && found.is_none() {
                match crate::hub::list(crate::hub::LOCAL_PORT, &crate::hub::session_computer()) {
                    Ok(l) if !l.is_empty() => found = Some(l),
                    Ok(_) => tried.push("Scan server (port 47800): your computer is connected but shares no scanners".into()),
                    Err(e) => tried.push(format!("Scan server (port 47800): {e}")),
                }
            }
            let (remote, note) = match found {
                Some(list) => (list, None),
                None => match client.as_ref().map(|t| (t, crate::link::list_remote(&t.addr, t.expect.as_deref()))) {
                    None if enabled && expect_client => (Vec::new(), Some(client_hint(&format!("your computer:{port}"), &tried))),
                    None => (Vec::new(), None),
                    Some((_, Ok(list))) => (list, None),
                    Some((_, Err(e))) if e.contains("answered as the computer") => (Vec::new(), Some(e)),
                    Some((t, Err(e))) => {
                        tried.push(format!("Network ({}): {e}", t.addr));
                        (Vec::new(), expect_client.then(|| client_hint(&t.addr, &tried)))
                    }
                },
            };
            if note.is_some() {
                log_line(true, &format!("Client scanners not found: {}", tried.join(" | ")));
            }
            let mut list = scanner::list_scanners();
            if !remote.is_empty() && client_only {
                list.retain(|s| s.backend == scanner::Backend::Sample);
            }
            let mut all = remote;
            all.extend(list);
            let _ = tx.send((all, note));
            ctx.request_repaint();
        });
        self.scanner_rx = Some(rx);
        self.last_scanner_refresh = Instant::now();
    }

    pub fn current_scanner(&self) -> ScannerInfo {
        let name = &self.profile().scanner_name;
        self.scanners
            .iter()
            .find(|s| &s.name == name)
            .cloned()
            .unwrap_or_else(|| {
                self.scanners.first().cloned().unwrap_or_else(|| {
                    if scanner::show_test() {
                        scanner::sample_scanner()
                    } else {
                        ScannerInfo { name: scanner::NO_SCANNER.into(), backend: scanner::Backend::Sample }
                    }
                })
            })
    }

    pub fn set_status(&mut self, text: impl Into<String>, kind: u8) {
        self.status = text.into();
        self.status_kind = kind;
    }

    // ---------------------------------------------------------------- scanning

    pub fn start_scan(&mut self, ctx: &egui::Context, preview: bool, auto_save: bool) {
        if self.job.is_some() {
            return;
        }
        if self.current_scanner().name == scanner::NO_SCANNER {
            self.set_status(self.t("No scanner found. Check that your scanner is on and that the ScanBridge client runs on your computer.").to_string(), 2);
            return;
        }
        let p = self.profile().clone();
        if !preview && p.color_mode == ColorMode::BlackWhite && p.format == FileFormat::Jpeg {
            self.message = Some((
                self.t("Scan").into(),
                "The \"Black/White\" color mode can't be saved as JPEG.\nPlease change the color mode or file format, then try to scan again.".into(),
            ));
            return;
        }
        if !preview && p.scanner_ui && !self.region.is_full() {
            self.message = Some((
                self.t("Scan").into(),
                "A scan region can't be used while Scanner UI is on. Please use the scanner's own region selection instead.".into(),
            ));
            return;
        }
        let sc = self.current_scanner();
        let mut size = PAGE_SIZES[p.page_size.min(PAGE_SIZES.len() - 1)];
        // The driver's physical page is at most 8.5 x 14 in.
        size.w_mm = size.w_mm.min(MAX_PAGE_IN.0 * 25.4);
        size.h_mm = size.h_mm.min(MAX_PAGE_IN.1 * 25.4);
        let dpi = if preview { self.options.preview_dpi } else { p.resolution };
        let req = ScanRequest {
            backend: sc.backend.clone(),
            dpi,
            mode: p.color_mode,
            page_w_mm: size.w_mm,
            page_h_mm: size.h_mm,
            source: p.document_source,
            duplex: p.duplex,
            scanner_ui: p.scanner_ui,
            adjust: Adjust {
                brightness: p.brightness,
                auto_brightness: p.auto_brightness,
                contrast: p.contrast,
                threshold: p.threshold,
                auto_threshold: p.auto_threshold,
                invert: p.invert,
                mode: p.color_mode,
            },
            region: self.region,
            skip_if_blank: p.skip_if_blank,
            preview,
            first_page_no: self.pages.len() as u32 + 1,
            transfer: crate::link::Transfer::from_settings(&self.server.client),
        };
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        scanner::start(req, cancel.clone(), tx, ctx.clone());
        self.log(&format!(
            "{} with '{}' at {} dpi, {:?}, engine {}",
            if preview { "Preview" } else { "Scan" },
            sc.name,
            dpi,
            p.color_mode,
            p.scan_engine
        ));
        self.job = Some(Job {
            rx,
            cancel,
            progress: 0.0,
            text: self.t("Scanning, please wait...").into(),
            preview,
            got: 0,
            skipped: 0,
            auto_save,
        });
    }

    pub fn stop_scan(&self) {
        if let Some(j) = &self.job {
            j.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn poll_job(&mut self, ctx: &egui::Context) {
        let Some(job) = self.job.as_mut() else { return };
        let mut finished: Option<Result<(), String>> = None;
        let mut new_pages = Vec::new();
        while let Ok(msg) = job.rx.try_recv() {
            match msg {
                ScanMsg::Progress(f, t) => {
                    job.progress = f;
                    job.text = t;
                }
                ScanMsg::Page(p) => {
                    job.got += 1;
                    new_pages.push(p);
                }
                ScanMsg::Skipped => job.skipped += 1,
                ScanMsg::Done => finished = Some(Ok(())),
                ScanMsg::Error(e) => finished = Some(Err(e)),
            }
        }
        let preview = job.preview;
        for p in new_pages {
            let tex = ctx.load_texture(format!("page-{}", p.label), imaging::to_color_image(&p.img, 1600), egui::TextureOptions::LINEAR);
            if preview {
                self.preview = Some((p, tex));
                self.show_preview = true;
            } else {
                self.pages.push(p);
                self.textures.push(tex);
                self.selected = Some(self.pages.len() - 1);
                self.show_preview = false;
            }
        }
        if let Some(res) = finished {
            let job = self.job.take().unwrap();
            match res {
                Ok(()) if job.preview => {
                    self.set_status(self.t("Drag on the preview to choose a scan region.").to_string(), 0);
                }
                Ok(()) => {
                    let mut msg = self.t("Successfully scanned.").to_string();
                    if job.skipped > 0 {
                        msg.push_str(&format!(" {} blank page(s) skipped.", job.skipped));
                    }
                    self.log(&format!("Scan finished: {} page(s), {} skipped", job.got, job.skipped));
                    self.set_status(msg, 1);
                    if job.auto_save {
                        self.save_to_location(ctx);
                    } else if self.profile().ask_for_pages && self.profile().document_source == DocSource::Flatbed {
                        self.ask_more = true;
                    }
                }
                Err(e) => {
                    let aborted = e.contains("aborted");
                    self.log(&format!("Scan failed: {e}"));
                    let text = if aborted { self.t("Scanning aborted.").to_string() } else { e.clone() };
                    self.set_status(text, 2);
                    // The small window shows the reason itself, above its Scan button.
                    if !aborted && !(self.handoff && self.simple) {
                        self.message = Some((self.t("Scan").into(), e));
                    }
                }
            }
        }
    }

    // ---------------------------------------------------------------- pages and files

    pub fn clear_pages(&mut self) {
        self.pages.clear();
        self.textures.clear();
        self.selected = None;
        self.preview = None;
        self.region = Region::full();
        self.show_preview = true;
    }

    fn delete_page(&mut self, i: usize) {
        if i < self.pages.len() {
            self.pages.remove(i);
            let _ = self.textures.remove(i);
            self.selected = if self.pages.is_empty() { None } else { Some(i.min(self.pages.len() - 1)) };
        }
    }

    fn open_files(&mut self, ctx: &egui::Context) {
        let Some(files) = rfd::FileDialog::new()
            .add_filter("Pictures", &["png", "jpg", "jpeg", "bmp", "tif", "tiff", "gif"])
            .pick_files()
        else {
            return;
        };
        for f in files {
            match std::fs::read(&f).ok().and_then(|b| image::load_from_memory(&b).ok()) {
                Some(img) => {
                    let label = f.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    let page = Page { img, dpi: 200, label };
                    let tex = ctx.load_texture(format!("open-{}", page.label), imaging::to_color_image(&page.img, 1600), egui::TextureOptions::LINEAR);
                    self.pages.push(page);
                    self.textures.push(tex);
                    self.selected = Some(self.pages.len() - 1);
                    self.show_preview = false;
                }
                None => self.message = Some((self.t("Open").into(), format!("Error loading image: {}", f.display()))),
            }
        }
        self.set_status(format!("{}: {}", self.t("Pages"), self.pages.len()), 0);
    }

    pub fn save_to_location(&mut self, ctx: &egui::Context) {
        let p = self.profile().clone();
        let dir = PathBuf::from(if p.save_location.trim().is_empty() {
            default_save_dir().to_string_lossy().into_owned()
        } else {
            p.save_location.clone()
        });
        let mut n = self.options.next_number;
        let mut path = dir.join(export::file_name(&self.options, p.format, n));
        while path.exists() && n < self.options.next_number + 10_000 {
            n += 1;
            path = dir.join(export::file_name(&self.options, p.format, n));
        }
        self.write_files(ctx, path, p.format, Some(n + 1));
    }

    pub fn save_as(&mut self, ctx: &egui::Context) {
        let p = self.profile().clone();
        let name = export::file_name(&self.options, p.format, self.options.next_number);
        if let Some(path) = rfd::FileDialog::new()
            .set_title(self.t("Save As..."))
            .set_file_name(name)
            .set_directory(&p.save_location)
            .add_filter(p.format.label(), &[p.format.ext()])
            .save_file()
        {
            self.write_files(ctx, path, p.format, None);
        }
    }

    fn write_files(&mut self, ctx: &egui::Context, path: PathBuf, format: FileFormat, next: Option<u32>) {
        if format == FileFormat::Jpeg && self.profile().color_mode == ColorMode::BlackWhite {
            self.message = Some((self.t("Save").into(), "Black/White pages can't be saved as JPEG. Choose PDF, TIFF, PNG or BMP.".into()));
            return;
        }
        match export::save(&self.pages, &path, format, &self.options) {
            Ok(files) => {
                if let Some(n) = next {
                    self.options.next_number = n;
                    self.options_edit.next_number = n;
                    let _ = save_options(&self.options);
                }
                self.log(&format!("Saved {} file(s): {}", files.len(), path.display()));
                let shown = if files.len() == 1 {
                    files[0].display().to_string()
                } else {
                    format!("{} files in {}", files.len(), path.parent().map(|d| d.display().to_string()).unwrap_or_default())
                };
                self.set_status(format!("Saved: {shown}"), 1);
                self.last_saved = Some(files[0].clone());
                if self.options.close_when_saved {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            Err(e) => {
                self.log(&format!("Save failed: {e}"));
                self.set_status(e.clone(), 2);
                self.message = Some((self.t("Save").into(), e));
            }
        }
    }

    pub fn copy_to_clipboard(&mut self) {
        let Some(i) = self.selected else {
            self.set_status("Select a page first.", 2);
            return;
        };
        let rgba = self.pages[i].img.to_rgba8();
        let data = arboard::ImageData {
            width: rgba.width() as usize,
            height: rgba.height() as usize,
            bytes: std::borrow::Cow::Owned(rgba.into_raw()),
        };
        match arboard::Clipboard::new().and_then(|mut c| c.set_image(data)) {
            Ok(()) => self.set_status("Page copied to the clipboard.", 1),
            Err(e) => self.set_status(format!("Could not copy: {e}"), 2),
        }
    }

    pub fn send_email(&mut self) {
        if self.pages.is_empty() {
            self.set_status("There is nothing to send yet.", 2);
            return;
        }
        let path = std::env::temp_dir().join(export::file_name(&self.options, FileFormat::Pdf, self.options.next_number));
        match export::save(&self.pages, &path, FileFormat::Pdf, &self.options).and_then(|_| export::email(&path)) {
            Ok(()) => self.set_status(format!("Attached {} to a new e-mail.", path.file_name().unwrap_or_default().to_string_lossy()), 1),
            Err(e) => self.message = Some((self.t("Send via e-mail").into(), e)),
        }
    }

    fn save_profiles_if_changed(&mut self, ctx: &egui::Context) {
        if self.profiles != self.profiles_saved && !ctx.input(|i| i.pointer.any_down()) {
            if save_profiles(&self.profiles).is_err() {
                self.set_status("Failed to save configuration.", 2);
            }
            self.profiles_saved = self.profiles.clone();
        }
    }

    // ---------------------------------------------------------------- UI pieces

    fn menu(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(self.t("File"), |ui| {
                if ui.button(self.t("Save")).clicked() {
                    self.save_to_location(&ctx);
                    ui.close();
                }
                if ui.button(self.t("Save As...")).clicked() {
                    self.save_as(&ctx);
                    ui.close();
                }
                if ui.button(self.t("Send via e-mail")).clicked() {
                    self.send_email();
                    ui.close();
                }
                if ui.button(self.t("Copy to clipboard")).clicked() {
                    self.copy_to_clipboard();
                    ui.close();
                }
                ui.separator();
                if ui.button(self.t("Exit")).clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button(self.t("Tools"), |ui| {
                if ui.button(self.t("Options")).clicked() {
                    self.options_edit = self.options.clone();
                    self.show_options = true;
                    ui.close();
                }
                if ui.button(self.t("Server settings")).clicked() {
                    self.server_edit = self.server.clone();
                    self.show_server = true;
                    ui.close();
                }
                if ui.button(self.t("Connected users")).clicked() {
                    self.sessions = scanner::connected_sessions();
                    self.show_users = true;
                    ui.close();
                }
                if ui.button(self.t("Install on this computer...")).clicked() {
                    self.show_install = true;
                    ui.close();
                }
                ui.separator();
                let label = if self.options.compact_view { "Switch to full view" } else { "Switch to compact view" };
                if ui.button(self.t(label)).clicked() {
                    self.set_compact(!self.options.compact_view);
                    ui.close();
                }
            });
            ui.menu_button(self.t("Info"), |ui| {
                if ui.button(self.t("About")).clicked() {
                    self.show_about = true;
                    ui.close();
                }
                if ui.button(self.t("Help")).clicked() {
                    self.show_help = true;
                    ui.close();
                }
            });
        });
    }

    pub fn set_compact(&mut self, on: bool) {
        self.options.compact_view = on;
        self.options_edit.compact_view = on;
        let _ = save_options(&self.options);
    }

    /// The small window a scanning program opens: the scanner, one Scan button, and the pages go
    /// straight back to the program when the scan is done. "More settings" opens the full window.
    fn simple_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let real: Vec<ScannerInfo> = self.scanners.iter().filter(|s| s.backend != scanner::Backend::Sample).cloned().collect();
        // Prefer the person's own scanner over the test scanner.
        if self.current_scanner().backend == scanner::Backend::Sample {
            if let Some(first) = real.first() {
                let cur = self.cur;
                self.profiles[cur].scanner_name = first.name.clone();
            }
        }
        // Until a scanner of the person's computer shows up, look again every few seconds.
        if real.is_empty() && self.scanner_rx.is_none() && self.job.is_none() && self.last_scanner_refresh.elapsed().as_secs() >= 5 {
            self.refresh_scanners(ctx);
        }
        // The scan is done: hand the pages over and close, or stay and say what went wrong.
        if self.simple_scan && self.job.is_none() && !self.ask_more {
            self.simple_scan = false;
            if !self.pages.is_empty() {
                match crate::handoff::send(&self.pages) {
                    Ok(path) => {
                        self.log(&format!("Sent {} pages to {}", self.pages.len(), path.display()));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    Err(e) => self.set_status(format!("{}: {e}", self.t("Couldn't hand the pages over")), 2),
                }
            } else if self.status_kind != 2 {
                self.set_status(self.t("No pages were scanned. Put the paper in the scanner and click Scan again.").to_string(), 2);
            }
        }

        egui::CentralPanel::default_margins().frame(Frame::new().fill(PANEL_BG).inner_margin(Margin::same(16))).show(ui, |ui| {
            ui.horizontal(|ui| {
                scanner_glyph(ui, 28.0);
                ui.label(RichText::new(self.t("Scan to the waiting program")).size(19.0).strong().color(INK));
            });
            ui.add_space(10.0);
            card(ui, |ui| {
                ui.label(RichText::new(self.t("Scanner (remembered for next time)")).color(MUTED));
                let current = self.current_scanner().name;
                let busy = self.job.is_some();
                ui.add_enabled_ui(!busy, |ui| {
                    egui::ComboBox::from_id_salt("simple-scanner").width(ui.available_width() - 4.0).selected_text(&current).show_ui(ui, |ui| {
                        for s in self.scanners.clone() {
                            if ui.selectable_label(s.name == current, &s.name).clicked() {
                                let cur = self.cur;
                                self.profiles[cur].scanner_name = s.name.clone();
                                self.log(&format!("Scanner chosen in the small window: {}", s.name));
                            }
                        }
                        ui.separator();
                        if ui.button(self.t("Refresh")).clicked() {
                            self.last_scanner_refresh = Instant::now() - std::time::Duration::from_secs(60);
                            self.refresh_scanners(ctx);
                        }
                    });
                });
                // How the paper goes in: the whole stack through the feeder (one or both sides,
                // until the feeder is empty), or one page on the glass.
                ui.add_space(6.0);
                let (l_feeder, l_glass, l_both, l_blank) = (
                    self.t("All sheets in the feeder"),
                    self.t("One page on the glass"),
                    self.t("Both sides"),
                    self.t("Leave out blank pages"),
                );
                let cur = self.cur;
                ui.add_enabled_ui(!busy, |ui| {
                    let p = &mut self.profiles[cur];
                    let mut feeder = p.document_source == DocSource::Feeder;
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut feeder, true, l_feeder);
                        ui.radio_value(&mut feeder, false, l_glass);
                    });
                    p.document_source = if feeder { DocSource::Feeder } else { DocSource::Flatbed };
                    ui.horizontal(|ui| {
                        ui.add_enabled(feeder, egui::Checkbox::new(&mut p.duplex, l_both));
                        ui.checkbox(&mut p.skip_if_blank, l_blank);
                    });
                    if !feeder {
                        p.duplex = false;
                    }
                });
                if real.is_empty() {
                    ui.add_space(4.0);
                    if self.scanner_rx.is_some() {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(14.0));
                            ui.label(RichText::new(self.t("Looking for your computer's scanners...")).color(MUTED));
                        });
                    } else {
                        ui.label(RichText::new(self.t("Your computer's scanners weren't found yet; looking again every few seconds.")).color(BAD));
                    }
                    if let Some(note) = self.client_note.clone() {
                        egui::CollapsingHeader::new(self.t("Why?")).id_salt("simple-why").show(ui, |ui| {
                            egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                                ui.label(RichText::new(note).size(12.0).color(MUTED));
                            });
                        });
                    }
                }
            });
            ui.add_space(10.0);
            if let Some(job) = &self.job {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(16.0));
                    ui.label(&job.text);
                });
                ui.add(egui::ProgressBar::new(job.progress).show_percentage());
            } else if !self.status.is_empty() && self.status_kind == 2 {
                ui.label(RichText::new(&self.status).color(BAD));
            }
            ui.add_space(10.0);
            // Test pages never go to the program.
            let can_scan = self.job.is_none() && self.current_scanner().backend != scanner::Backend::Sample;
            let scan = ui.add_enabled(can_scan, primary_button(self.t("Scan")).min_size(Vec2::new(ui.available_width(), 44.0)));
            if scan.clicked() {
                self.pages.clear();
                self.textures.clear();
                self.selected = None;
                self.set_status(String::new(), 0);
                self.simple_scan = true;
                self.log("Scan clicked in the small window");
                self.start_scan(ctx, false, false);
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.link(self.t("More settings")).clicked() {
                    self.simple = false;
                    ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(Vec2::new(980.0, 640.0)));
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(1240.0, 800.0)));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(self.t("Cancel")).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
            });
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some(job) = &self.job {
                ui.add(egui::Spinner::new().size(14.0));
                ui.label(&job.text);
                ui.add(egui::ProgressBar::new(job.progress).desired_width(220.0).show_percentage());
            } else {
                let color = match self.status_kind {
                    1 => GOOD,
                    2 => BAD,
                    _ => MUTED,
                };
                ui.label(RichText::new(&self.status).color(color));
                if let Some(path) = self.last_saved.clone() {
                    if self.status_kind == 1 && ui.link("Show in folder").clicked() {
                        export::open_folder(path.parent().unwrap_or(&path));
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(format!("v{VERSION}")).color(MUTED));
                ui.separator();
                let (dot, text) = if self.remote_session { (GOOD, "Remote desktop session") } else { (MUTED, "Local session") };
                ui.label(RichText::new(text).color(MUTED));
                let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, dot);
                ui.separator();
                ui.label(RichText::new(format!("{}: {}", self.t("Pages"), self.pages.len())).color(MUTED));
            });
        });
    }

    fn left_panel(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let lang = self.server.language.clone();
        let t = |s: &'static str| tr(&lang, s);
        let mut refresh = false;
        let mut show_note = false;
        let client_note = self.client_note.clone();
        let scroll_h = (ui.available_height() - 52.0).max(100.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(scroll_h).show(ui, |ui| {
            ui.add_space(6.0);
            section_title(ui, t("Select profile"));
            ui.horizontal(|ui| {
                let names: Vec<String> = self.profiles.iter().map(|p| p.profile_name.clone()).collect();
                let mut cur = self.cur;
                egui::ComboBox::from_id_salt("profile")
                    .width(196.0)
                    .selected_text(names[cur].clone())
                    .show_ui(ui, |ui| {
                        for (i, n) in names.iter().enumerate() {
                            ui.selectable_value(&mut cur, i, n);
                        }
                    });
                if cur != self.cur {
                    self.cur = cur;
                    self.options.last_profile = names[cur].clone();
                    let _ = save_options(&self.options);
                }
                if ui.button("+").on_hover_text(t("New Profile...")).clicked() {
                    self.new_profile = Some(String::new());
                    self.new_profile_error.clear();
                }
                let can_delete = self.profile().profile_name != "Default";
                if ui.add_enabled(can_delete, egui::Button::new("−")).on_hover_text(t("Delete")).clicked() {
                    self.confirm_delete = true;
                }
            });
            ui.add_space(10.0);

            card(ui, |ui| {
                section_title(ui, t("Scanner Options"));
                ui.add_space(2.0);
                let scanners = self.scanners.clone();
                let loading = self.scanner_rx.is_some();
                let current = self.current_scanner().name;
                let p = &mut self.profiles[self.cur];
                grid(ui, "scan-grid", |ui| {
                    ui.label(t("Select scanner"));
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("scanner")
                            .width(if loading { 128.0 } else { 152.0 })
                            .selected_text(short(&current, 17))
                            .show_ui(ui, |ui| {
                                for s in &scanners {
                                    ui.selectable_value(&mut p.scanner_name, s.name.clone(), &s.name);
                                }
                                ui.separator();
                                if ui.button(t("Refresh")).clicked() {
                                    refresh = true;
                                }
                            });
                        if loading {
                            ui.add(egui::Spinner::new().size(14.0));
                        }
                    });
                    ui.end_row();
                    if let Some(note) = &client_note {
                        ui.label("");
                        let r = ui
                            .add(egui::Label::new(RichText::new(t("Your computer's scanners: not found")).color(BAD).size(12.0).underline()).sense(Sense::click()))
                            .on_hover_text(note.as_str());
                        if r.clicked() {
                            show_note = true;
                        }
                        ui.end_row();
                    }

                    ui.label(t("Scan engine"));
                    combo(ui, "engine", &mut p.scan_engine, &SCAN_ENGINES.map(|s| s.to_string()));
                    ui.end_row();

                    ui.label(t("Document source"));
                    egui::ComboBox::from_id_salt("source")
                        .width(160.0)
                        .selected_text(tr(&lang, p.document_source.key()))
                        .show_ui(ui, |ui| {
                            for s in [DocSource::Flatbed, DocSource::Feeder] {
                                ui.selectable_value(&mut p.document_source, s, tr(&lang, s.key()));
                            }
                        });
                    ui.end_row();

                    ui.label(t("Resolution"));
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("dpi")
                            .width(96.0)
                            .selected_text(format!("{} dpi", p.resolution))
                            .show_ui(ui, |ui| {
                                for r in RESOLUTIONS {
                                    ui.selectable_value(&mut p.resolution, r, format!("{r} dpi"));
                                }
                            });
                        ui.add(egui::DragValue::new(&mut p.resolution).range(crate::model::DPI_MIN..=crate::model::DPI_MAX).speed(1.0));
                    });
                    ui.end_row();

                    ui.label(t("Color mode"));
                    egui::ComboBox::from_id_salt("mode")
                        .width(160.0)
                        .selected_text(tr(&lang, p.color_mode.key()))
                        .show_ui(ui, |ui| {
                            for m in ColorMode::ALL {
                                ui.selectable_value(&mut p.color_mode, m, tr(&lang, m.key()));
                            }
                        });
                    ui.end_row();

                    ui.label(t("Size"));
                    combo(ui, "size", &mut p.page_size, &PAGE_SIZES.map(|s| s.name.to_string()));
                    ui.end_row();

                    ui.label(t("Brightness"));
                    ui.add_enabled(!p.auto_brightness, egui::Slider::new(&mut p.brightness, crate::model::TONE_MIN..=crate::model::TONE_MAX).trailing_fill(true));
                    ui.end_row();
                    ui.label(t("Contrast"));
                    ui.add(egui::Slider::new(&mut p.contrast, crate::model::TONE_MIN..=crate::model::TONE_MAX).trailing_fill(true));
                    ui.end_row();
                    let bw = p.color_mode == ColorMode::BlackWhite;
                    ui.add_enabled(bw, egui::Label::new(t("Threshold")));
                    ui.add_enabled(bw && !p.auto_threshold, egui::Slider::new(&mut p.threshold, 0..=255).trailing_fill(true));
                    ui.end_row();
                });
                ui.add_space(4.0);
                egui::Grid::new("checks").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                    ui.checkbox(&mut p.auto_brightness, t("Auto brightness"));
                    let bw = p.color_mode == ColorMode::BlackWhite;
                    ui.add_enabled(bw, egui::Checkbox::new(&mut p.auto_threshold, t("Auto threshold")));
                    ui.end_row();
                    ui.checkbox(&mut p.invert, t("Invert"));
                    ui.checkbox(&mut p.skip_if_blank, t("Skip if blank"));
                    ui.end_row();
                    ui.checkbox(&mut p.ask_for_pages, t("Ask for more pages"));
                    let feeder = p.document_source == DocSource::Feeder;
                    ui.add_enabled(feeder, egui::Checkbox::new(&mut p.duplex, t("Duplex")))
                        .on_disabled_hover_text("Duplex needs the document feeder.");
                    ui.end_row();
                    ui.checkbox(&mut p.scanner_ui, t("Scanner UI"))
                        .on_hover_text("Show the scanner's own window instead of these settings (Windows scanners).");
                    ui.end_row();
                });
            });
            ui.add_space(10.0);
            card(ui, |ui| {
                let p = &mut self.profiles[self.cur];
                ui.horizontal(|ui| {
                    ui.label(t("Save location"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        egui::ComboBox::from_id_salt("format")
                            .width(80.0)
                            .selected_text(p.format.label())
                            .show_ui(ui, |ui| {
                                for f in FileFormat::ALL {
                                    ui.selectable_value(&mut p.format, f, f.label());
                                }
                            });
                        ui.label(t("Format"));
                    });
                });
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut p.save_location).desired_width(ui.available_width() - 44.0));
                    if ui.button("…").on_hover_text(t("Browse...")).clicked() {
                        if let Some(d) = rfd::FileDialog::new().set_directory(&p.save_location).pick_folder() {
                            p.save_location = d.to_string_lossy().into_owned();
                        }
                    }
                });
            });
            ui.add_space(8.0);
        });
        ui.add_space(8.0);
        let busy = self.job.is_some();
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 8.0) / 2.0;
            if ui.add_enabled(!busy, egui::Button::new(t("Preview")).min_size(Vec2::new(w, 36.0))).clicked() {
                self.start_scan(&ctx, true, false);
            }
            if busy {
                if ui.add(danger_button(t("Stop")).min_size(Vec2::new(w, 36.0))).clicked() {
                    self.stop_scan();
                }
            } else if ui.add(primary_button(t("Scan")).min_size(Vec2::new(w, 36.0))).clicked() {
                self.start_scan(&ctx, false, false);
            }
        });
        if refresh {
            self.refresh_scanners(&ctx);
        }
        if show_note {
            if let Some(n) = &self.client_note {
                self.message = Some((self.t("Your computer's scanners").into(), n.clone()));
            }
        }
    }

    fn documents_panel(&mut self, ui: &mut egui::Ui) {
        let lang = self.server.language.clone();
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            section_title(ui, tr(&lang, "Documents"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(format!("{}", self.pages.len())).color(MUTED));
            });
        });
        let mut clicked = None;
        let mut delete = None;
        let list_h = (ui.available_height() - 44.0).max(60.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(list_h).show(ui, |ui| {
            if self.pages.is_empty() {
                ui.add_space(30.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("No pages yet").color(MUTED));
                });
            }
            for (i, tex) in self.textures.iter().enumerate() {
                let sel = self.selected == Some(i) && !self.show_preview;
                let w = ui.available_width() - 4.0;
                let size = tex.size_vec2();
                let th = (w - 24.0) * size.y / size.x.max(1.0);
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, th + 34.0), Sense::click());
                let painter = ui.painter();
                let fill = if sel {
                    Color32::from_rgb(0xE3, 0xEE, 0xFB)
                } else if resp.hovered() {
                    Color32::from_rgb(0xF0, 0xF3, 0xF7)
                } else {
                    Color32::TRANSPARENT
                };
                painter.rect(rect, CornerRadius::same(6), fill, Stroke::new(if sel { 1.5 } else { 0.0 }, ACCENT), egui::StrokeKind::Inside);
                let img_rect = Rect::from_min_size(rect.min + Vec2::new(12.0, 8.0), Vec2::new(w - 24.0, th));
                painter.rect_filled(img_rect.translate(Vec2::new(2.0, 2.0)), 2.0, Color32::from_black_alpha(30));
                painter.image(tex.id(), img_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                painter.text(
                    Pos2::new(rect.center().x, img_rect.max.y + 13.0),
                    egui::Align2::CENTER_CENTER,
                    &self.pages[i].label,
                    egui::FontId::proportional(12.0),
                    MUTED,
                );
                if resp.clicked() {
                    clicked = Some(i);
                }
                resp.context_menu(|ui| {
                    if ui.button(tr(&lang, "Delete")).clicked() {
                        delete = Some(i);
                        ui.close();
                    }
                });
                ui.add_space(4.0);
            }
        });
        if let Some(i) = clicked {
            self.selected = Some(i);
            self.show_preview = false;
        }
        if let Some(i) = delete {
            self.delete_page(i);
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 8.0) / 2.0;
            let has = self.selected.is_some() && !self.pages.is_empty();
            if ui.add_enabled(has, egui::Button::new(tr(&lang, "Delete")).min_size(Vec2::new(w, 28.0))).clicked() {
                if let Some(i) = self.selected {
                    self.delete_page(i);
                }
            }
            let any = !self.pages.is_empty() || self.preview.is_some();
            if ui.add_enabled(any, egui::Button::new(tr(&lang, "Clear")).min_size(Vec2::new(w, 28.0))).clicked() {
                self.clear_pages();
            }
        });
    }

    fn center(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let lang = self.server.language.clone();
        ui.horizontal(|ui| {
            let busy = self.job.is_some();
            if ui.selectable_label(self.show_preview, tr(&lang, "Preview")).clicked() {
                self.show_preview = true;
            }
            let page_label = self.selected.map(|i| self.pages[i].label.clone()).unwrap_or_else(|| tr(&lang, "Pages").to_string());
            if ui.add_enabled(self.selected.is_some(), egui::Button::selectable(!self.show_preview, page_label)).clicked() {
                self.show_preview = false;
            }
            ui.separator();
            if ui.add_enabled(!self.region.is_full(), egui::Button::new(tr(&lang, "Restore selection"))).clicked() {
                self.region = Region::full();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add_enabled(!self.pages.is_empty() && !busy, primary_button(tr(&lang, "Save"))).clicked() {
                    self.save_to_location(&ctx);
                }
                if ui.add_enabled(!busy, egui::Button::new(tr(&lang, "Open"))).clicked() {
                    self.open_files(&ctx);
                }
                if ui
                    .add_enabled(self.selected.is_some(), egui::Button::new(tr(&lang, "Copy")))
                    .on_hover_text(tr(&lang, "Copy to clipboard"))
                    .clicked()
                {
                    self.copy_to_clipboard();
                }
            });
        });
        ui.add_space(6.0);
        let avail = ui.available_rect_before_wrap();
        let (stage, resp) = ui.allocate_exact_size(avail.size(), Sense::drag());
        let painter = ui.painter_at(stage);
        painter.rect_filled(stage, CornerRadius::same(8), STAGE_BG);

        let (tex, show_region) = if self.show_preview {
            (self.preview.as_ref().map(|(_, t)| t.clone()), true)
        } else {
            (self.selected.and_then(|i| self.textures.get(i).cloned()), false)
        };
        let Some(tex) = tex else {
            empty_stage(&painter, stage, tr(&lang, "Click Preview for a quick look, or Scan to start."), self.job.as_ref().map(|j| j.text.as_str()));
            return;
        };
        let size = tex.size_vec2();
        let inner = stage.shrink(18.0);
        let scale = (inner.width() / size.x).min(inner.height() / size.y);
        let img_rect = Rect::from_center_size(inner.center(), size * scale);
        painter.rect_filled(img_rect.translate(Vec2::new(3.0, 4.0)), 2.0, Color32::from_black_alpha(40));
        painter.image(tex.id(), img_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);

        if show_region {
            // Drag on the preview to choose the part of the page the next scan keeps.
            let to_frac = |p: Pos2| {
                Pos2::new(
                    ((p.x - img_rect.min.x) / img_rect.width()).clamp(0.0, 1.0),
                    ((p.y - img_rect.min.y) / img_rect.height()).clamp(0.0, 1.0),
                )
            };
            if resp.drag_started() {
                self.drag_from = resp.interact_pointer_pos().map(to_frac);
            }
            if resp.dragged() {
                if let (Some(a), Some(b)) = (self.drag_from, resp.interact_pointer_pos().map(to_frac)) {
                    if (a - b).length() > 0.005 {
                        self.region = Region { x0: a.x, y0: a.y, x1: b.x, y1: b.y }.normalized();
                    }
                }
            }
            if resp.drag_stopped() {
                self.drag_from = None;
            }
            if !self.region.is_full() {
                let size = PAGE_SIZES[self.profile().page_size.min(PAGE_SIZES.len() - 1)];
                draw_region(&painter, img_rect, self.region, size.w_mm, size.h_mm);
            }
            if resp.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
            }
        }
    }

    fn compact_view(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let lang = self.server.language.clone();
        let t = |s: &'static str| tr(&lang, s);
        let mut go_full = false;
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() - 400.0).max(10.0) / 2.0);
            ui.set_max_width(440.0);
            card(ui, |ui| {
                ui.vertical_centered(|ui| {
                    scanner_glyph(ui, 46.0);
                    ui.add_space(4.0);
                    ui.label(RichText::new(t("Save Options")).size(18.0).strong());
                });
                ui.add_space(8.0);
                let scanners = self.scanners.clone();
                let current = self.current_scanner().name;
                let p = &mut self.profiles[self.cur];
                grid(ui, "compact", |ui| {
                    ui.label(t("Select scanner"));
                    egui::ComboBox::from_id_salt("c-scanner").width(220.0).selected_text(short(&current, 28)).show_ui(ui, |ui| {
                        for s in &scanners {
                            ui.selectable_value(&mut p.scanner_name, s.name.clone(), &s.name);
                        }
                    });
                    ui.end_row();
                    ui.label(t("Format type:"));
                    egui::ComboBox::from_id_salt("c-format").width(220.0).selected_text(p.format.label()).show_ui(ui, |ui| {
                        for f in FileFormat::ALL {
                            ui.selectable_value(&mut p.format, f, f.label());
                        }
                    });
                    ui.end_row();
                    ui.label(t("Save location"));
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut p.save_location).desired_width(186.0));
                        if ui.button("…").clicked() {
                            if let Some(d) = rfd::FileDialog::new().pick_folder() {
                                p.save_location = d.to_string_lossy().into_owned();
                            }
                        }
                    });
                    ui.end_row();
                });
                ui.add_space(14.0);
                let busy = self.job.is_some();
                ui.vertical_centered(|ui| {
                    if busy {
                        if ui.add(danger_button(t("Stop")).min_size(Vec2::new(200.0, 40.0))).clicked() {
                            self.stop_scan();
                        }
                    } else if ui.add(primary_button(t("Scan")).min_size(Vec2::new(200.0, 40.0))).clicked() {
                        self.clear_pages();
                        self.start_scan(&ctx, false, true);
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new("Scans are saved straight to the save location.").color(MUTED).size(12.0));
                    ui.add_space(4.0);
                    if ui.link(t("Switch to full view")).clicked() {
                        go_full = true;
                    }
                });
            });
        });
        if go_full {
            self.set_compact(false);
        }
    }

    fn screenshot(&mut self, ctx: &egui::Context) {
        let Some(shot) = self.shot.as_mut() else { return };
        ctx.request_repaint();
        shot.frames += 1;
        if shot.frames >= 120 && !shot.requested {
            shot.requested = true;
            let slot = shot.result.clone();
            let c2 = ctx.clone();
            ctx.request_screenshot(move |img| {
                *slot.lock().unwrap() = Some(img);
                c2.request_repaint();
            });
        }
        if shot.requested && shot.frames > 900 {
            eprintln!("screenshot timed out");
            std::process::exit(2);
        }
        let got = shot.result.lock().unwrap().take();
        if let Some(img) = got {
            let [w, h] = img.size;
            let mut buf = image::RgbaImage::new(w as u32, h as u32);
            for (i, px) in img.pixels.iter().enumerate() {
                let [r, g, b, a] = px.to_array();
                buf.put_pixel((i % w) as u32, (i / w) as u32, image::Rgba([r, g, b, a]));
            }
            if let Some(dir) = shot.path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            match buf.save(&shot.path) {
                Ok(()) => println!("saved screenshot to {}", shot.path.display()),
                Err(e) => eprintln!("could not save screenshot: {e}"),
            }
            std::process::exit(0);
        }
    }
}

impl eframe::App for ScanApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_job(&ctx);
        if let Some(rx) = &self.scanner_rx {
            if let Ok((list, note)) = rx.try_recv() {
                if let Some(n) = &note {
                    if self.client_note.as_deref() != Some(n.as_str()) {
                        self.log(n);
                    }
                }
                self.client_note = note;
                self.scanners = list;
                self.scanner_rx = None;
                if self.scanners.iter().all(|s| s.backend == scanner::Backend::Sample) {
                    self.log("No scanners detected.");
                }
            }
        }
        // Dynamic redirection: look for newly connected scanners every 30 seconds.
        if self.server.enabled && self.job.is_none() && self.shot.is_none() && self.last_scanner_refresh.elapsed().as_secs() >= 30 {
            self.refresh_scanners(&ctx);
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(5));
        // The small window a scanning program opens stays above that program.
        let on_top = self.options.top_most_server || (self.handoff && self.simple);
        if self.applied_top_most != Some(on_top) && self.shot.is_none() {
            self.applied_top_most = Some(on_top);
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(if on_top {
                egui::WindowLevel::AlwaysOnTop
            } else {
                egui::WindowLevel::Normal
            }));
        }

        let simple = self.handoff && self.simple;
        if !simple {
            egui::Panel::top("menu")
                .frame(Frame::new().fill(Color32::WHITE).inner_margin(Margin::symmetric(8, 4)).stroke(Stroke::new(1.0, BORDER)))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        scanner_glyph(ui, 20.0);
                        ui.label(RichText::new("ScanBridge").strong().color(INK));
                        ui.add_space(8.0);
                        self.menu(ui);
                    });
                });
        }
        // No scanner window wanted: scan as soon as the scanners are known, then hand the pages
        // over and close.
        match self.handoff_auto {
            1 if self.scanner_rx.is_none() && self.job.is_none() && self.current_scanner().backend == scanner::Backend::Sample => {
                // No real scanner reached (the user's computer didn't answer): never send test
                // pages; show the window with the reason under the scanner list instead.
                self.handoff_auto = 0;
                self.log("The scanning program asked for no scanner window, but no scanner was found: showing the window");
            }
            1 if self.scanner_rx.is_none()
                && self.job.is_none()
                && self.scanners.iter().filter(|s| s.backend != scanner::Backend::Sample).count() > 1
                && !self.scanners.iter().any(|s| s.name == self.profile().scanner_name) =>
            {
                // Several scanners and none chosen yet: let the person pick (it is remembered).
                self.handoff_auto = 0;
                self.log("The scanning program asked for no scanner window, but no scanner was chosen yet: showing the window");
            }
            1 if self.scanner_rx.is_none() && self.job.is_none() => {
                self.handoff_auto = 2;
                self.log("The scanning program asked for no scanner window: scanning straight away");
                self.start_scan(&ctx, false, false);
            }
            2 if self.job.is_none() => {
                self.handoff_auto = 3;
                if self.pages.is_empty() {
                    // Nothing scanned: keep the window open with the reason and the Scan button,
                    // instead of closing without a word.
                    self.handoff_auto = 0;
                    self.simple = true;
                    if self.status_kind != 2 {
                        self.set_status(self.t("No pages were scanned. Put the paper in the scanner and click Scan again.").to_string(), 2);
                    }
                    self.log("The automatic scan gave no pages: showing the window");
                } else {
                    match crate::handoff::send(&self.pages) {
                        Ok(path) => self.log(&format!("Sent {} pages to {}", self.pages.len(), path.display())),
                        Err(e) => self.log(&format!("Couldn't hand the pages over: {e}")),
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            _ => {}
        }
        if simple {
            self.simple_view(ui, &ctx);
            crate::dialogs::show(self, &ctx);
            self.save_profiles_if_changed(&ctx);
            self.screenshot(&ctx);
            return;
        }
        if self.handoff {
            egui::Panel::top("handoff")
                .frame(Frame::new().fill(Color32::from_rgb(0xE8, 0xF1, 0xFB)).inner_margin(Margin::symmetric(10, 6)).stroke(Stroke::new(1.0, BORDER)))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(self.t("A program is waiting for scanned pages.")).color(INK));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(self.t("Cancel")).clicked() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            let label = format!("{} ({})", self.t("Send pages"), self.pages.len());
                            if ui.add_enabled(!self.pages.is_empty() && self.job.is_none(), primary_button(&label)).clicked() {
                                match crate::handoff::send(&self.pages) {
                                    Ok(path) => {
                                        self.log(&format!("Sent {} pages to {}", self.pages.len(), path.display()));
                                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                    }
                                    Err(e) => self.message = Some((self.t("Send pages").into(), e)),
                                }
                            }
                        });
                    });
                });
        }
        egui::Panel::bottom("status")
            .frame(Frame::new().fill(Color32::WHITE).inner_margin(Margin::symmetric(10, 5)).stroke(Stroke::new(1.0, BORDER)))
            .show(ui, |ui| self.status_bar(ui));

        if self.options.compact_view {
            egui::CentralPanel::default_margins().frame(Frame::new().fill(PANEL_BG)).show(ui, |ui| self.compact_view(ui));
        } else {
            egui::Panel::left("settings")
                .resizable(false)
                .exact_size(336.0)
                .frame(Frame::new().fill(PANEL_BG).inner_margin(Margin::symmetric(12, 6)))
                .show(ui, |ui| self.left_panel(ui));
            egui::Panel::right("documents")
                .resizable(false)
                .exact_size(190.0)
                .frame(Frame::new().fill(Color32::WHITE).inner_margin(Margin::symmetric(10, 6)).stroke(Stroke::new(1.0, BORDER)))
                .show(ui, |ui| self.documents_panel(ui));
            egui::CentralPanel::default_margins()
                .frame(Frame::new().fill(Color32::WHITE).inner_margin(Margin::same(12)))
                .show(ui, |ui| self.center(ui));
        }

        crate::dialogs::show(self, &ctx);
        self.save_profiles_if_changed(&ctx);
        self.screenshot(&ctx);
    }
}

/// Explains, in plain words, why the person's own scanners didn't show up.
fn client_hint(addr: &str, tried: &[String]) -> String {
    let what = if tried.is_empty() { String::new() } else { format!("What was tried:\n- {}\n\n", tried.join("\n- ")) };
    what + &format!(
        "Your computer didn't answer, through the Remote Desktop connection or at {addr}, so only this server's scanners are listed.\n\n\
         - Install ScanBridge as client on the Windows computer the scanner is plugged into (Tools > Install on this computer). That also adds ScanBridge to your Remote Desktop apps (Windows App, Remote Desktop Connection).\n\
         - Then close your remote apps and open them again: the scanner link travels inside the Remote Desktop connection, so it works from the office, from home, through gateways and Azure Virtual Desktop.\n\
         - If it still doesn't show up, ask your administrator whether Remote Desktop add-ins are blocked on your computer.\n\
         - If the plugin can't load, the server reaches your computer over the network instead (port {}): that works in the office network or over VPN; enter your computer's name under Tools > Server settings > Client computer if needed.",
        addr.rsplit(':').next().unwrap_or("47501")
    )
}
