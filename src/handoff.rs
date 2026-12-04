//! Hand-off with ScanBridge's scanner driver (`twain-ds/`, which programs such as Microsoft Access
//! scan through), following these rules:
//! * the driver starts the server program with the argument `/datasource` and waits for it to
//!   close; ScanBridge's driver adds `/autoscan` when the scanning program asked for
//!   no scanner window;
//! * every setting the scanning program makes is written as `NAME=value` in `param.ini`;
//! * the pages come back as one multi-page TIFF; its page count is the number of pages handed
//!   over, and no file means the scan was cancelled.
//!
//! The files live in the user's own `%APPDATA%\ScanBridge\handoff` folder, so every user on a
//! shared server has their own.

use crate::imaging::Page;
use crate::model::{ColorMode, DocSource, Profile, TiffCompression};
use std::collections::HashMap;
use std::path::PathBuf;

/// True when a driver started this program to collect pages.
pub fn requested() -> bool {
    std::env::args().skip(1).any(|a| a.eq_ignore_ascii_case("/datasource") || a == "--datasource")
}

/// True when the scanning program asked for no scanner window: scan and hand over at once.
pub fn automatic() -> bool {
    std::env::args().skip(1).any(|a| a.eq_ignore_ascii_case("/autoscan"))
}

/// The hand-off folder: the user's roaming application-data folder, `ScanBridge\handoff`.
fn folder() -> PathBuf {
    dirs::config_dir().unwrap_or_else(std::env::temp_dir).join("ScanBridge").join("handoff")
}

pub fn result_path() -> PathBuf {
    folder().join("pages.tiff")
}

/// Reads `param.ini`; later lines win, as the driver only ever appends.
fn read_params() -> HashMap<String, i32> {
    let mut out = HashMap::new();
    let Ok(text) = std::fs::read_to_string(folder().join("param.ini")) else { return out };
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let Ok(raw) = v.trim().parse::<u64>() else { continue };
        // One-value settings are written as the raw 32-bit item; the whole part of a TWAIN
        // fixed-point number (and every integer type) sits in the low 16 bits.
        out.insert(k.trim().to_ascii_uppercase(), (raw as u32 & 0xffff) as u16 as i16 as i32);
    }
    out
}

/// Applies the settings a scanning program asked for to the profile. Returns how many applied.
pub fn apply_params(p: &mut Profile) -> usize {
    let params = read_params();
    let mut n = 0;
    for (k, v) in &params {
        match k.as_str() {
            "ICAP_XRESOLUTION" => p.resolution = (*v).clamp(crate::model::DPI_MIN as i32, crate::model::DPI_MAX as i32) as u32,
            "ICAP_PIXELTYPE" => {
                p.color_mode = match v {
                    0 => ColorMode::BlackWhite,
                    1 => ColorMode::Gray,
                    _ => ColorMode::Color,
                }
            }
            "ICAP_BRIGHTNESS" => p.brightness = (*v).clamp(crate::model::TONE_MIN, crate::model::TONE_MAX),
            "ICAP_CONTRAST" => p.contrast = (*v).clamp(crate::model::TONE_MIN, crate::model::TONE_MAX),
            "ICAP_THRESHOLD" => {
                p.threshold = (*v).clamp(0, 255) as u8;
                p.auto_threshold = false;
            }
            "CAP_FEEDERENABLED" => p.document_source = if *v != 0 { DocSource::Feeder } else { DocSource::Flatbed },
            "CAP_DUPLEXENABLED" => p.duplex = *v != 0,
            _ => continue,
        }
        n += 1;
    }
    n
}

/// Writes the pages for the waiting driver.
pub fn send(pages: &[Page]) -> Result<PathBuf, String> {
    let path = result_path();
    std::fs::create_dir_all(folder()).map_err(|e| e.to_string())?;
    crate::export::write_tiff(pages, &path, TiffCompression::Lzw)?;
    Ok(path)
}
