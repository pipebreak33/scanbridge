#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod dialogs;
mod export;
mod handoff;
mod hub;
mod i18n;
mod imaging;
mod install;
mod link;
#[cfg(windows)]
mod rdpchan;
mod model;
mod scanner;
mod tray;
mod ui_kit;

use std::path::PathBuf;

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    let screenshot = args
        .iter()
        .position(|a| a == "--screenshot")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from);
    if let Some(dir) = args.iter().position(|a| a == "--selftest").and_then(|i| args.get(i + 1)) {
        std::process::exit(match selftest(&PathBuf::from(dir)) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("selftest failed: {e}");
                1
            }
        });
    }
    if let Some(i) = args.iter().position(|a| a == "--link-test") {
        let addr = args.get(i + 1).cloned().unwrap_or_else(|| format!("127.0.0.1:{}", link::DEFAULT_PORT));
        let out = PathBuf::from(args.get(i + 2).cloned().unwrap_or_else(|| "link-test".into()));
        std::process::exit(match link_test(&addr, &out) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("link test failed: {e}");
                1
            }
        });
    }
    if let Some(i) = args.iter().position(|a| a == "--install" || a == "--uninstall") {
        let port = args
            .iter()
            .position(|a| a == "--port")
            .and_then(|i| args.get(i + 1))
            .and_then(|p| p.parse().ok())
            .unwrap_or(link::DEFAULT_PORT);
        let result = if args[i] == "--uninstall" {
            install::uninstall()
        } else {
            match args.get(i + 1).and_then(|r| install::Role::parse(r)) {
                Some(role) => install::install(role, port),
                None => Err("Say which: --install server or --install client".into()),
            }
        };
        let (ok, text) = match result {
            Ok(t) => (true, t),
            Err(e) => (false, e),
        };
        println!("{text}");
        // The Windows program has no console window, so also show the answer in a box.
        if cfg!(windows) {
            let _ = rfd::MessageDialog::new()
                .set_title("ScanBridge")
                .set_description(&text)
                .set_level(if ok { rfd::MessageLevel::Info } else { rfd::MessageLevel::Error })
                .show();
        }
        std::process::exit(if ok { 0 } else { 1 });
    }
    // Run once per user at sign-in on the server (and after the server install).
    if args.iter().any(|a| a == "--default-scanner") {
        #[cfg(windows)]
        install::make_default_scanner();
        std::process::exit(0);
    }
    // The scan server's meeting point for clients that dial in (started with Windows on the
    // server; no window).
    if args.iter().any(|a| a == "--hub" || a.eq_ignore_ascii_case("/hub")) {
        if let Err(e) = hub::serve_forever() {
            model::log_line(true, &format!("Scan server hub not started: {e}"));
            std::process::exit(1);
        }
    }
    let client_mode = args.iter().any(|a| a == "--client" || a.eq_ignore_ascii_case("/client"));
    let quiet = screenshot.is_some();
    // `--tray`: start in the notification area without opening the window (at sign-in).
    let tray_start = args.iter().any(|a| a == "--tray" || a.eq_ignore_ascii_case("/tray"));
    // The client is already running in this session: open its window instead of a second copy.
    #[cfg(windows)]
    if client_mode && tray::open_running() {
        return Ok(());
    }
    #[cfg(windows)]
    if client_mode && !quiet {
        std::thread::spawn(install::register_plugin_for_this_user);
    }

    let icon = egui::IconData { rgba: tray::icon_rgba(64), width: 64, height: 64 };
    let mut viewport = if client_mode {
        egui::ViewportBuilder::default().with_title("ScanBridge client").with_inner_size([520.0, 560.0]).with_min_inner_size([420.0, 420.0])
    } else if handoff::requested() {
        // Opened by a scanning program: a small window with one Scan button, above the program.
        egui::ViewportBuilder::default()
            .with_title("ScanBridge")
            .with_inner_size([470.0, 420.0])
            .with_min_inner_size([420.0, 380.0])
            .with_window_level(egui::WindowLevel::AlwaysOnTop)
    } else {
        egui::ViewportBuilder::default().with_title("ScanBridge").with_inner_size([1240.0, 800.0]).with_min_inner_size([980.0, 640.0])
    };
    viewport = viewport.with_icon(icon);
    if client_mode && tray_start && cfg!(windows) {
        viewport = viewport.with_visible(false);
    }
    if quiet {
        // Checks run this in the background: don't take focus from the person.
        viewport = viewport.with_active(false);
        #[cfg(windows)]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }

    let options = native_options(viewport.clone(), quiet);
    install_crash_report();
    let result = run(&args, client_mode, options, screenshot.clone());
    #[cfg(windows)]
    let result = match result {
        Err(first) => {
            model::log_line(true, &format!("Couldn't start with DirectX ({first}); trying OpenGL"));
            let mut options = native_options(viewport, quiet);
            options.renderer = eframe::Renderer::Glow;
            run(&args, client_mode, options, screenshot).map_err(|second| {
                eframe::Error::AppCreation(format!("DirectX: {first}\nOpenGL: {second}").into())
            })
        }
        ok => ok,
    };
    if let Err(e) = &result {
        tell_person(&format!(
            "ScanBridge couldn't open its window on this computer.\n\n{e}\n\nOn Windows Server, use Windows Server 2016 or newer with the latest updates. On a server without a graphics card the program draws with Windows' own software renderer, which comes with DirectX 12."
        ));
    }
    result
}

fn native_options(viewport: egui::ViewportBuilder, quiet: bool) -> eframe::NativeOptions {
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions { viewport, ..Default::default() };
    #[cfg(target_os = "macos")]
    if quiet {
        options.event_loop_builder = Some(Box::new(|builder| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            builder.with_activate_ignoring_other_apps(false);
        }));
    }
    let _ = quiet;
    options.run_and_return = false;
    #[cfg(windows)]
    {
        options.renderer = eframe::Renderer::Wgpu;
        options.wgpu_options = windows_wgpu();
        // Lets a second try (with OpenGL) run in the same program if DirectX fails.
        options.run_and_return = true;
    }
    options
}

/// Shows a message box (the Windows program has no console window to print to) and logs it.
fn tell_person(text: &str) {
    model::log_line(true, text);
    eprintln!("{text}");
    if cfg!(windows) {
        let _ = rfd::MessageDialog::new()
            .set_title("ScanBridge")
            .set_description(text)
            .set_level(rfd::MessageLevel::Error)
            .show();
    }
}

/// A crash is written to the log and, on the main thread, shown to the person instead of the
/// program silently disappearing.
fn install_crash_report() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let main = std::thread::current().name() == Some("main");
        let msg = format!("ScanBridge stopped because of an error: {info}");
        model::log_line(true, &msg);
        if main && cfg!(windows) {
            let _ = rfd::MessageDialog::new().set_title("ScanBridge").set_description(&msg).set_level(rfd::MessageLevel::Error).show();
        }
        default(info);
    }));
}

/// DirectX 12 first, then Vulkan or OpenGL; any adapter that can draw to the window, a real
/// graphics card before Windows' software renderer (WARP).
#[cfg(windows)]
fn windows_wgpu() -> eframe::egui_wgpu::WgpuConfiguration {
    use eframe::egui_wgpu::{wgpu, WgpuConfiguration, WgpuSetup};
    let mut cfg = WgpuConfiguration::default();
    if let WgpuSetup::CreateNew(c) = &mut cfg.wgpu_setup {
        c.instance_descriptor.backends = wgpu::Backends::DX12 | wgpu::Backends::VULKAN | wgpu::Backends::GL;
        c.native_adapter_selector = Some(std::sync::Arc::new(|adapters: &[wgpu::Adapter], surface: Option<&wgpu::Surface<'_>>| {
            let usable: Vec<&wgpu::Adapter> = adapters.iter().filter(|a| surface.is_none_or(|s| a.is_surface_supported(s))).collect();
            let rank = |a: &wgpu::Adapter| {
                let info = a.get_info();
                let kind = match info.device_type {
                    wgpu::DeviceType::DiscreteGpu => 0,
                    wgpu::DeviceType::IntegratedGpu => 1,
                    wgpu::DeviceType::VirtualGpu => 2,
                    wgpu::DeviceType::Other => 3,
                    wgpu::DeviceType::Cpu => 4,
                };
                let api = match info.backend {
                    wgpu::Backend::Dx12 => 0,
                    wgpu::Backend::Vulkan => 1,
                    _ => 2,
                };
                (kind, api)
            };
            let best = usable.into_iter().min_by_key(|a| rank(a)).ok_or_else(|| {
                let names: Vec<String> = adapters.iter().map(|a| format!("{} ({:?})", a.get_info().name, a.get_info().backend)).collect();
                format!("no graphics adapter can draw the window (found: {})", if names.is_empty() { "none".into() } else { names.join(", ") })
            })?;
            crate::model::log_line(true, &format!("Drawing with {} ({:?})", best.get_info().name, best.get_info().backend));
            Ok(best.clone())
        }));
    }
    cfg
}

fn run(args: &[String], client_mode: bool, options: eframe::NativeOptions, screenshot: Option<PathBuf>) -> eframe::Result {
    if client_mode {
        let port = args
            .iter()
            .position(|a| a == "--port")
            .and_then(|i| args.get(i + 1))
            .and_then(|p| p.parse().ok())
            .unwrap_or(link::DEFAULT_PORT);
        return eframe::run_native("ScanBridge client", options, Box::new(move |cc| Ok(Box::new(link::ClientApp::new(cc, port)))));
    }
    // Clients that dial in need the hub; start it here when the server's own isn't running.
    #[cfg(windows)]
    if screenshot.is_none() {
        hub::ensure_running();
        std::thread::spawn(install::make_default_scanner);
    }
    eframe::run_native(
        "ScanBridge",
        options,
        Box::new(move |cc| Ok(Box::new(app::ScanApp::new(cc, screenshot)))),
    )
}

/// Checks the client link end to end: asks a running client for its scanners, scans three
/// sheets on both sides from its test scanner and saves what arrives.
fn link_test(addr: &str, out: &std::path::Path) -> Result<(), String> {
    // "self": run a client inside this test on a spare port.
    let addr = if addr == "self" {
        let state = std::sync::Arc::new(std::sync::Mutex::new(link::ClientState::default()));
        link::serve(47599, state, egui::Context::default());
        std::thread::sleep(std::time::Duration::from_millis(500));
        "127.0.0.1:47599"
    } else {
        addr
    };
    scanner::set_show_test(true);
    let list = link::list_remote(addr, None)?;
    for s in &list {
        println!("client scanner: {}", s.name);
    }
    let sc = list.iter().find(|s| matches!(&s.backend, scanner::Backend::Remote { inner, .. } if **inner == scanner::Backend::Sample)).ok_or("the client offers no test scanner")?;
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;

    // Two users on one server: each must only ever reach their own computer.
    let me = model::computer_name();
    link::list_remote(addr, Some(&me)).map_err(|e| format!("own computer refused: {e}"))?;
    match link::list_remote(addr, Some("SOMEONE-ELSES-PC")) {
        Err(e) => println!("other user's computer: refused ({e})"),
        Ok(_) => return Err("a list from the wrong computer was accepted".into()),
    }
    if let scanner::Backend::Remote { addr: a, inner, .. } = &sc.backend {
        let wrong = scanner::Backend::Remote { addr: a.clone(), inner: inner.clone(), computer: "SOMEONE-ELSES-PC".into() };
        let req = scanner::ScanRequest {
            backend: wrong,
            dpi: 50,
            mode: model::ColorMode::Gray,
            page_w_mm: 210.0,
            page_h_mm: 297.0,
            source: model::DocSource::Flatbed,
            duplex: false,
            scanner_ui: false,
            adjust: imaging::Adjust { brightness: 0, auto_brightness: false, contrast: 0, threshold: 128, auto_threshold: true, invert: false, mode: model::ColorMode::Gray },
            region: imaging::Region::full(),
            skip_if_blank: false,
            preview: true,
            first_page_no: 1,
            transfer: link::Transfer::default(),
        };
        let (tx, rx) = std::sync::mpsc::channel();
        scanner::start(req, std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)), tx, egui::Context::default());
        let mut refused = false;
        for m in rx {
            match m {
                scanner::ScanMsg::Error(e) => {
                    println!("scan meant for another computer: refused ({e})");
                    refused = true;
                    break;
                }
                scanner::ScanMsg::Page(_) => return Err("a scan meant for another computer was carried out".into()),
                scanner::ScanMsg::Done => break,
                _ => {}
            }
        }
        if !refused {
            return Err("a scan meant for another computer wasn't refused".into());
        }
    }
    for (name, transfer) in [
        ("jpeg", link::Transfer::default()),
        ("png", link::Transfer { lossy: false, ..Default::default() }),
        ("raw", link::Transfer { raw: true, ..Default::default() }),
    ] {
        let req = scanner::ScanRequest {
            backend: sc.backend.clone(),
            dpi: 100,
            mode: model::ColorMode::Gray,
            page_w_mm: 210.0,
            page_h_mm: 297.0,
            source: model::DocSource::Feeder,
            duplex: true,
            scanner_ui: false,
            adjust: imaging::Adjust { brightness: 0, auto_brightness: false, contrast: 0, threshold: 128, auto_threshold: true, invert: false, mode: model::ColorMode::Gray },
            region: imaging::Region::full(),
            skip_if_blank: true,
            preview: false,
            first_page_no: 1,
            transfer,
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let t0 = std::time::Instant::now();
        scanner::start(req, cancel, tx, egui::Context::default());
        let (mut pages, mut skipped, mut bytes) = (0, 0, 0usize);
        for m in rx {
            match m {
                scanner::ScanMsg::Page(p) => {
                    pages += 1;
                    let path = out.join(format!("{name}_{pages}.png"));
                    p.img.save(&path).map_err(|e| e.to_string())?;
                    bytes += std::fs::metadata(&path).map(|m| m.len() as usize).unwrap_or(0);
                    println!("{name}: page '{}' {}x{} at {} dpi", p.label, p.img.width(), p.img.height(), p.dpi);
                }
                scanner::ScanMsg::Skipped => skipped += 1,
                scanner::ScanMsg::Done => break,
                scanner::ScanMsg::Error(e) => return Err(e),
                scanner::ScanMsg::Progress(..) => {}
            }
        }
        println!("{name}: {pages} pages, {skipped} blank skipped, {:.1}s, saved {bytes} bytes", t0.elapsed().as_secs_f32());
        if pages != 4 || skipped != 2 {
            return Err(format!("{name}: expected 4 pages and 2 skipped"));
        }
    }
    Ok(())
}

/// Scans the test page in every colour mode and saves every file format into `dir`.
fn selftest(dir: &std::path::Path) -> Result<(), String> {
    use model::*;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let size = PAGE_SIZES[0];
    let dpi = 150;
    let (w, h) = (imaging::mm_to_px(size.w_mm, dpi), imaging::mm_to_px(size.h_mm, dpi));
    let raw = imaging::sample_page(w, h, 1, false);
    let blank = imaging::sample_page(w, h, 2, true);
    let opts = Options { date_time: false, ..Options::default() };
    for mode in ColorMode::ALL {
        let adj = imaging::Adjust { brightness: 100, auto_brightness: false, contrast: 200, threshold: 128, auto_threshold: true, invert: false, mode };
        let img = imaging::process(&raw, &adj);
        let b = imaging::process(&blank, &adj);
        println!(
            "{:?}: ink share page {:.4} blank {:.4} -> blank? {} / {}",
            mode,
            imaging::ink_share(&img),
            imaging::ink_share(&b),
            imaging::is_blank(&img),
            imaging::is_blank(&b)
        );
        let region = imaging::Region { x0: 0.05, y0: 0.4, x1: 0.95, y1: 0.8 };
        let pages = vec![
            imaging::Page { img: img.clone(), dpi, label: "1".into() },
            imaging::Page { img: imaging::crop(&img, region), dpi, label: "2".into() },
        ];
        for f in FileFormat::ALL {
            if f == FileFormat::Jpeg && mode == ColorMode::BlackWhite {
                continue;
            }
            let name = format!("{:?}_{}", mode, export::file_name(&opts, f, 1));
            for file in export::save(&pages, &dir.join(&name), f, &opts)? {
                println!("wrote {} ({} bytes)", file.display(), std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0));
            }
        }
    }
    let zip = Options { pdf_compression: PdfCompression::Zip, date_time: false, ..Options::default() };
    let adj = imaging::Adjust { brightness: 0, auto_brightness: true, contrast: 0, threshold: 128, auto_threshold: true, invert: true, mode: ColorMode::Gray };
    let page = imaging::Page { img: imaging::process(&raw, &adj), dpi, label: "z".into() };
    export::save(&[page], &dir.join("zip_inverted.pdf"), FileFormat::Pdf, &zip)?;
    println!("file name example: {}", export::file_name(&Options { username_prefix: true, ..Options::default() }, FileFormat::Pdf, 7));
    Ok(())
}
