//! Saving pages: multi-page PDF and TIFF, or one picture file per page.

use crate::imaging::Page;
use crate::model::{FileFormat, Options, PdfCompression, TiffCompression};
use image::DynamicImage;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Builds a file name from the Options: [user_]name[_date][_number].ext
pub fn file_name(opts: &Options, format: FileFormat, number: u32) -> String {
    let mut parts: Vec<String> = Vec::new();
    if opts.username_prefix {
        parts.push(crate::model::user_name());
    }
    let base = opts.file_name.trim();
    parts.push(if base.is_empty() { "Scan".into() } else { base.to_string() });
    if opts.date_time {
        let fmt = if opts.date_format.trim().is_empty() { "%Y-%m-%d_%H%M%S" } else { opts.date_format.as_str() };
        let mut s = String::new();
        use std::fmt::Write as _;
        if write!(s, "{}", chrono::Local::now().format(fmt)).is_err() {
            s = chrono::Local::now().format("%Y-%m-%d_%H%M%S").to_string();
        }
        parts.push(s.replace(['/', '\\', ':'], "-"));
    }
    if opts.auto_number {
        parts.push(format!("{:03}", number));
    }
    format!("{}.{}", parts.join("_"), format.ext())
}

/// Saves the pages. Returns the files written.
pub fn save(pages: &[Page], path: &Path, format: FileFormat, opts: &Options) -> Result<Vec<PathBuf>, String> {
    if pages.is_empty() {
        return Err("There is nothing to save yet.".into());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("Failed to create folder: {e}"))?;
    }
    match format {
        FileFormat::Pdf => {
            write_pdf(pages, path, opts)?;
            Ok(vec![path.to_path_buf()])
        }
        FileFormat::Tiff => {
            write_tiff(pages, path, opts.tif_compression)?;
            Ok(vec![path.to_path_buf()])
        }
        _ => {
            let mut written = Vec::new();
            for (i, p) in pages.iter().enumerate() {
                let target = if pages.len() == 1 {
                    path.to_path_buf()
                } else {
                    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    path.with_file_name(format!("{}_p{}.{}", stem, i + 1, format.ext()))
                };
                write_picture(&p.img, &target, format, opts.jpeg_quality)?;
                written.push(target);
            }
            Ok(written)
        }
    }
}

fn locked(e: impl std::fmt::Display) -> String {
    format!("The file is locked or can't be written ({e}).")
}

fn write_picture(img: &DynamicImage, path: &Path, format: FileFormat, quality: u8) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(locked)?;
    let mut w = std::io::BufWriter::new(file);
    match format {
        FileFormat::Jpeg => {
            let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut w, quality.clamp(1, 100));
            let img = match img {
                DynamicImage::ImageLuma8(_) => img.clone(),
                _ => DynamicImage::ImageRgb8(img.to_rgb8()),
            };
            img.write_with_encoder(enc).map_err(|e| e.to_string())
        }
        FileFormat::Png => img.write_to(&mut w, image::ImageFormat::Png).map_err(|e| e.to_string()),
        FileFormat::Bmp => DynamicImage::ImageRgb8(img.to_rgb8()).write_to(&mut w, image::ImageFormat::Bmp).map_err(|e| e.to_string()),
        _ => Err("unsupported".into()),
    }
}

pub fn write_tiff(pages: &[Page], path: &Path, comp: TiffCompression) -> Result<(), String> {
    use tiff::encoder::{colortype, compression::DeflateLevel, Compression, Rational, TiffEncoder};
    use tiff::tags::ResolutionUnit;
    let file = std::fs::File::create(path).map_err(locked)?;
    let compression = match comp {
        TiffCompression::None => Compression::Uncompressed,
        TiffCompression::Lzw => Compression::Lzw,
        TiffCompression::Deflate => Compression::Deflate(DeflateLevel::Balanced),
        TiffCompression::PackBits => Compression::Packbits,
    };
    let mut enc = TiffEncoder::new(std::io::BufWriter::new(file)).map_err(|e| e.to_string())?.with_compression(compression);
    for p in pages {
        let res = Rational { n: p.dpi, d: 1 };
        match &p.img {
            DynamicImage::ImageLuma8(g) => {
                let mut im = enc.new_image::<colortype::Gray8>(g.width(), g.height()).map_err(|e| e.to_string())?;
                im.resolution(ResolutionUnit::Inch, res);
                im.write_data(g.as_raw()).map_err(|e| e.to_string())?;
            }
            other => {
                let rgb = other.to_rgb8();
                let mut im = enc.new_image::<colortype::RGB8>(rgb.width(), rgb.height()).map_err(|e| e.to_string())?;
                im.resolution(ResolutionUnit::Inch, res);
                im.write_data(rgb.as_raw()).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

/// A small PDF writer: one page per scan, sized from the scan's resolution, picture stored as
/// JPEG (DCTDecode) or lossless ZIP (FlateDecode).
pub fn pdf_bytes(pages: &[Page], opts: &Options) -> Result<Vec<u8>, String> {
    let mut out: Vec<u8> = Vec::new();
    let mut offsets: Vec<usize> = Vec::new();
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let n = pages.len();
    // Objects: 1 catalog, 2 pages, then per page: page, image, content.
    let obj_id = |page: usize, k: usize| 3 + page * 3 + k;
    let push_obj = |out: &mut Vec<u8>, offsets: &mut Vec<usize>, body: &[u8]| {
        offsets.push(out.len());
        out.extend_from_slice(body);
    };
    push_obj(&mut out, &mut offsets, b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", obj_id(i, 0))).collect();
    push_obj(
        &mut out,
        &mut offsets,
        format!("2 0 obj\n<< /Type /Pages /Kids [{}] /Count {} >>\nendobj\n", kids.join(" "), n).as_bytes(),
    );
    for (i, p) in pages.iter().enumerate() {
        let (w, h) = (p.img.width(), p.img.height());
        let dpi = p.dpi.max(1) as f32;
        let (pw, ph) = (w as f32 * 72.0 / dpi, h as f32 * 72.0 / dpi);
        let gray = matches!(p.img, DynamicImage::ImageLuma8(_));
        let space = if gray { "/DeviceGray" } else { "/DeviceRGB" };
        let bw = gray && p.img.as_luma8().map(|g| g.pixels().all(|px| px[0] == 0 || px[0] == 255)).unwrap_or(false);
        let (data, filter, bpc): (Vec<u8>, &str, u8) = if opts.pdf_compression == PdfCompression::Jpeg && !bw {
            let mut buf = Vec::new();
            let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, opts.jpeg_quality.clamp(1, 100));
            let img = if gray { p.img.clone() } else { DynamicImage::ImageRgb8(p.img.to_rgb8()) };
            img.write_with_encoder(enc).map_err(|e| e.to_string())?;
            (buf, "/DCTDecode", 8)
        } else {
            let (raw, bpc) = if bw {
                // Pack black/white pages to one bit per pixel.
                let g = p.img.as_luma8().unwrap();
                let row = (w as usize).div_ceil(8);
                let mut packed = vec![0u8; row * h as usize];
                for (x, y, px) in g.enumerate_pixels() {
                    if px[0] > 127 {
                        packed[y as usize * row + x as usize / 8] |= 0x80 >> (x % 8);
                    }
                }
                (packed, 1)
            } else if gray {
                (p.img.as_luma8().unwrap().as_raw().clone(), 8)
            } else {
                (p.img.to_rgb8().into_raw(), 8)
            };
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(6));
            z.write_all(&raw).map_err(|e| e.to_string())?;
            (z.finish().map_err(|e| e.to_string())?, "/FlateDecode", bpc)
        };
        let content = format!("q {:.2} 0 0 {:.2} 0 0 cm /Im0 Do Q\n", pw, ph);
        push_obj(
            &mut out,
            &mut offsets,
            format!(
                "{} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /XObject << /Im0 {} 0 R >> >> /Contents {} 0 R >>\nendobj\n",
                obj_id(i, 0), pw, ph, obj_id(i, 1), obj_id(i, 2)
            )
            .as_bytes(),
        );
        let mut img_obj = format!(
            "{} 0 obj\n<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace {} /BitsPerComponent {} /Filter {} /Length {} >>\nstream\n",
            obj_id(i, 1), w, h, space, bpc, filter, data.len()
        )
        .into_bytes();
        img_obj.extend_from_slice(&data);
        img_obj.extend_from_slice(b"\nendstream\nendobj\n");
        push_obj(&mut out, &mut offsets, &img_obj);
        push_obj(
            &mut out,
            &mut offsets,
            format!("{} 0 obj\n<< /Length {} >>\nstream\n{}endstream\nendobj\n", obj_id(i, 2), content.len(), content).as_bytes(),
        );
    }
    let xref = out.len();
    let count = offsets.len() + 1;
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", count).as_bytes());
    for off in &offsets {
        out.extend_from_slice(format!("{:010} 00000 n \n", off).as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n", count, xref).as_bytes());
    Ok(out)
}

fn write_pdf(pages: &[Page], path: &Path, opts: &Options) -> Result<(), String> {
    let bytes = pdf_bytes(pages, opts)?;
    std::fs::write(path, bytes).map_err(locked)
}

/// Opens the system's way to e-mail a file: a new Mail message on macOS, the folder plus a
/// new message on Windows.
pub fn email(path: &Path) -> Result<(), String> {
    let r = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg("-a").arg("Mail").arg(path).spawn()
    } else if cfg!(windows) {
        let _ = std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
        std::process::Command::new("cmd").args(["/C", "start", "", "mailto:?subject=Scanned%20document"]).spawn()
    } else {
        std::process::Command::new("xdg-email").arg("--attach").arg(path).spawn()
    };
    r.map(|_| ()).map_err(|_| "Error sending e-mail.".into())
}

pub fn open_folder(path: &Path) {
    let _ = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(path).spawn()
    } else if cfg!(windows) {
        std::process::Command::new("explorer").arg(path).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(path).spawn()
    };
}
