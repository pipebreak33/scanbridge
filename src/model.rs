//! Settings, scan profiles and where they are kept on disk.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ColorMode {
    Color,
    Gray,
    BlackWhite,
}

impl ColorMode {
    pub const ALL: [ColorMode; 3] = [ColorMode::Color, ColorMode::Gray, ColorMode::BlackWhite];
    pub fn key(self) -> &'static str {
        match self {
            ColorMode::Color => "Color",
            ColorMode::Gray => "Grayscale",
            ColorMode::BlackWhite => "Black/White",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum DocSource {
    Flatbed,
    Feeder,
}

impl DocSource {
    pub fn key(self) -> &'static str {
        match self {
            DocSource::Flatbed => "Flatbed",
            DocSource::Feeder => "Document feeder",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum FileFormat {
    Pdf,
    Tiff,
    Jpeg,
    Png,
    Bmp,
}

impl FileFormat {
    pub const ALL: [FileFormat; 5] =
        [FileFormat::Pdf, FileFormat::Tiff, FileFormat::Jpeg, FileFormat::Png, FileFormat::Bmp];
    pub fn label(self) -> &'static str {
        match self {
            FileFormat::Pdf => "PDF",
            FileFormat::Tiff => "TIFF",
            FileFormat::Jpeg => "JPEG",
            FileFormat::Png => "PNG",
            FileFormat::Bmp => "BMP",
        }
    }
    pub fn ext(self) -> &'static str {
        match self {
            FileFormat::Pdf => "pdf",
            FileFormat::Tiff => "tif",
            FileFormat::Jpeg => "jpg",
            FileFormat::Png => "png",
            FileFormat::Bmp => "bmp",
        }
    }
}

/// Page sizes in millimetres.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct PageSize {
    pub name: &'static str,
    pub w_mm: f32,
    pub h_mm: f32,
}

pub const PAGE_SIZES: [PageSize; 7] = [
    PageSize { name: "A4 (210 x 297 mm)", w_mm: 210.0, h_mm: 297.0 },
    PageSize { name: "Letter (8.5 x 11 in)", w_mm: 215.9, h_mm: 279.4 },
    PageSize { name: "Legal (8.5 x 14 in)", w_mm: 215.9, h_mm: 355.6 },
    PageSize { name: "A5 (148 x 210 mm)", w_mm: 148.0, h_mm: 210.0 },
    PageSize { name: "B5 (176 x 250 mm)", w_mm: 176.0, h_mm: 250.0 },
    PageSize { name: "Executive (7.25 x 10.5 in)", w_mm: 184.2, h_mm: 266.7 },
    PageSize { name: "Business card (85 x 55 mm)", w_mm: 85.0, h_mm: 55.0 },
];

pub const RESOLUTIONS: [u32; 7] = [75, 100, 150, 200, 300, 600, 1200];
/// Scanner value ranges.
/// Resolution: every whole value 1..=1200 dpi, current/default 200.
pub const DPI_MIN: u32 = 1;
pub const DPI_MAX: u32 = 1200;
pub const DPI_DEFAULT: u32 = 200;
/// Brightness and contrast: -1000..=1000, step 1, default 0.
pub const TONE_MIN: i32 = -1000;
pub const TONE_MAX: i32 = 1000;
/// Threshold: 0..=255, step 1, default 128.
pub const THRESHOLD_DEFAULT: u8 = 128;
/// Default frame 0,0 - 8.5 x 11 in (Letter); largest page 8.5 x 14 in (Legal).
pub const DEFAULT_PAGE_SIZE: usize = 1;
pub const MAX_PAGE_IN: (f32, f32) = (8.5, 14.0);
pub const PREVIEW_DPIS: [u32; 4] = [50, 75, 100, 150];

/// A main scanning engine plus nine alternatives (stored per profile).
pub const SCAN_ENGINES: [&str; 10] = [
    "Default engine",
    "Engine 1",
    "Engine 2",
    "Engine 3",
    "Engine 4",
    "Engine 5",
    "Engine 6",
    "Engine 7",
    "Engine 8",
    "Engine 9",
];

/// One saved set of scanner choices.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Profile {
    pub profile_name: String,
    pub scanner_name: String,
    pub scan_engine: usize,
    pub document_source: DocSource,
    pub resolution: u32,
    pub color_mode: ColorMode,
    pub page_size: usize,
    pub brightness: i32,
    pub auto_brightness: bool,
    pub contrast: i32,
    pub threshold: u8,
    pub auto_threshold: bool,
    pub invert: bool,
    pub skip_if_blank: bool,
    pub ask_for_pages: bool,
    pub duplex: bool,
    pub scanner_ui: bool,
    pub save_location: String,
    pub format: FileFormat,
}

impl Default for Profile {
    fn default() -> Self {
        Profile {
            profile_name: "Default".into(),
            scanner_name: String::new(),
            scan_engine: 0,
            document_source: DocSource::Flatbed,
            resolution: DPI_DEFAULT,
            color_mode: ColorMode::Color,
            page_size: DEFAULT_PAGE_SIZE,
            brightness: 0,
            auto_brightness: false,
            contrast: 0,
            threshold: THRESHOLD_DEFAULT,
            auto_threshold: true,
            invert: false,
            skip_if_blank: false,
            ask_for_pages: false,
            duplex: false,
            scanner_ui: false,
            save_location: default_save_dir().to_string_lossy().into_owned(),
            format: FileFormat::Pdf,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum TiffCompression {
    None,
    Lzw,
    Deflate,
    PackBits,
}

impl TiffCompression {
    pub const ALL: [TiffCompression; 4] =
        [TiffCompression::None, TiffCompression::Lzw, TiffCompression::Deflate, TiffCompression::PackBits];
    pub fn label(self) -> &'static str {
        match self {
            TiffCompression::None => "None",
            TiffCompression::Lzw => "LZW",
            TiffCompression::Deflate => "ZIP (Deflate)",
            TiffCompression::PackBits => "PackBits",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum PdfCompression {
    Jpeg,
    Zip,
}

impl PdfCompression {
    pub fn label(self) -> &'static str {
        match self {
            PdfCompression::Jpeg => "JPEG (smaller)",
            PdfCompression::Zip => "ZIP (lossless)",
        }
    }
}

/// The per-user "Options" dialog.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Options {
    pub preview_dpi: u32,
    pub file_name: String,
    pub date_time: bool,
    pub date_format: String,
    pub username_prefix: bool,
    pub auto_number: bool,
    pub jpeg_quality: u8,
    pub tif_compression: TiffCompression,
    pub pdf_compression: PdfCompression,
    pub top_most_server: bool,
    pub top_most_local: bool,
    pub logging: bool,
    pub close_when_saved: bool,
    pub ask_for_pages_driver: bool,
    pub compact_view: bool,
    /// List the built-in test scanner (sample pages) among the scanners. Off by default.
    pub show_test_scanner: bool,
    pub last_profile: String,
    pub next_number: u32,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            preview_dpi: 75,
            file_name: "Scan".into(),
            date_time: true,
            date_format: "%Y-%m-%d_%H%M%S".into(),
            username_prefix: false,
            auto_number: true,
            jpeg_quality: 75,
            tif_compression: TiffCompression::Lzw,
            pdf_compression: PdfCompression::Jpeg,
            top_most_server: false,
            top_most_local: false,
            logging: false,
            close_when_saved: false,
            ask_for_pages_driver: false,
            compact_view: false,
            show_test_scanner: false,
            last_profile: "Default".into(),
            next_number: 1,
        }
    }
}

/// Server-wide settings.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ClientConfig {
    #[serde(rename = "allowLossyCompression")]
    pub allow_lossy_compression: bool,
    #[serde(rename = "bundledMemoryTransfer")]
    pub bundled_memory_transfer: bool,
    #[serde(rename = "jpegCompressionLevel")]
    pub jpeg_compression_level: u8,
    #[serde(rename = "rawCommunicationOnly")]
    pub raw_communication_only: bool,
    #[serde(rename = "zipCompressionLevel")]
    pub zip_compression_level: u8,
}

impl Default for ClientConfig {
    fn default() -> Self {
        ClientConfig {
            allow_lossy_compression: true,
            bundled_memory_transfer: true,
            jpeg_compression_level: 70,
            raw_communication_only: false,
            zip_compression_level: 4,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ServerSettings {
    #[serde(rename = "m_clientConfig")]
    pub client: ClientConfig,
    #[serde(rename = "m_defaultProxy")]
    pub default_proxy: u8,
    #[serde(rename = "m_doLog")]
    pub do_log: bool,
    #[serde(rename = "m_dontShowClientWarningMessage")]
    pub dont_show_client_warning: bool,
    #[serde(rename = "m_enabled")]
    pub enabled: bool,
    /// 1 = use client scanners only, 2 = use both server and client scanners.
    #[serde(rename = "m_proxUsage")]
    pub prox_usage: u8,
    #[serde(rename = "m_useDynamicChannels")]
    pub use_dynamic_channels: bool,
    pub language: String,
    /// The person's own computer running the client (empty: the Remote Desktop client computer).
    pub client_address: String,
    pub client_port: u16,
}

impl Default for ServerSettings {
    fn default() -> Self {
        ServerSettings {
            client: ClientConfig::default(),
            default_proxy: 1,
            do_log: false,
            dont_show_client_warning: false,
            enabled: true,
            prox_usage: 1,
            use_dynamic_channels: true,
            language: "en".into(),
            client_address: String::new(),
            client_port: crate::link::DEFAULT_PORT,
        }
    }
}

pub fn config_dir() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(std::env::temp_dir);
    let dir = base.join("ScanBridge");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn default_save_dir() -> PathBuf {
    dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("Scans")
}

fn load_json<T: for<'de> Deserialize<'de> + Default>(name: &str) -> (T, bool) {
    let path = config_dir().join(name);
    match std::fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str(&text) {
            Ok(v) => (v, true),
            Err(_) => (T::default(), false),
        },
        Err(_) => (T::default(), true),
    }
}

fn save_json<T: Serialize>(name: &str, value: &T) -> Result<(), String> {
    let path = config_dir().join(name);
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| e.to_string())
}

pub fn load_options() -> (Options, bool) {
    load_json("options.json")
}
pub fn save_options(o: &Options) -> Result<(), String> {
    save_json("options.json", o)
}
pub fn load_server() -> (ServerSettings, bool) {
    load_json("server-settings.json")
}
pub fn save_server(s: &ServerSettings) -> Result<(), String> {
    save_json("server-settings.json", s)
}
pub fn load_profiles() -> (Vec<Profile>, bool) {
    let (mut list, ok): (Vec<Profile>, bool) = load_json("profiles.json");
    if !list.iter().any(|p| p.profile_name == "Default") {
        list.insert(0, Profile::default());
    }
    (list, ok)
}
pub fn save_profiles(p: &[Profile]) -> Result<(), String> {
    save_json("profiles.json", &p)
}

/// A profile name must be non-empty, short and free of characters that break file names.
pub fn valid_profile_name(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty() && n.len() <= 40 && !n.chars().any(|c| "\\/:*?\"<>|".contains(c))
}

/// Small rotating log (1 MB per file, one old file kept).
pub fn log_line(enabled: bool, msg: &str) {
    if !enabled {
        return;
    }
    use std::io::Write;
    let path = config_dir().join("scanbridge.log");
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > 1024 * 1024 {
            let _ = std::fs::rename(&path, config_dir().join("scanbridge.1.log"));
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{} INFO {}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), msg);
    }
}

/// This computer's name, as other computers know it.
pub fn computer_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            std::process::Command::new("hostname").output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "this computer".into())
}

pub fn user_name() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "user".into())
}
