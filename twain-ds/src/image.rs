//! Pages: read from ScanBridge's multi-page TIFF, then shaped into what the scanning program asked
//! for (black and white, grey or colour) and packed as a Windows bitmap, a file or rows.

use crate::twain::{TWPT_BW, TWPT_GRAY};
use std::path::Path;

/// One page as ScanBridge sent it: grey (1 sample) or colour (3 samples, red-green-blue).
#[derive(Clone)]
pub struct Page {
    pub width: u32,
    pub height: u32,
    pub samples: u8,
    pub data: Vec<u8>,
}

pub fn read_pages(path: &Path) -> Result<Vec<Page>, String> {
    use tiff::decoder::{Decoder, DecodingResult};
    use tiff::ColorType;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut dec = Decoder::new(std::io::BufReader::new(file)).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    loop {
        let (width, height) = dec.dimensions().map_err(|e| e.to_string())?;
        let samples = match dec.colortype().map_err(|e| e.to_string())? {
            ColorType::Gray(8) => 1,
            ColorType::RGB(8) => 3,
            ColorType::RGBA(8) => 4,
            other => return Err(format!("unexpected page colours {other:?}")),
        };
        let DecodingResult::U8(mut data) = dec.read_image().map_err(|e| e.to_string())? else {
            return Err("unexpected page samples".into());
        };
        if samples == 4 {
            data = data.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        }
        out.push(Page { width, height, samples: samples.min(3), data });
        if !dec.more_images() {
            break;
        }
        dec.next_image().map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// A page shaped for transfer: rows without padding, 1 bit (white = 1, black = 0), 8 bits grey or
/// 24 bits red-green-blue per pixel.
#[derive(Clone)]
pub struct Shaped {
    pub width: u32,
    pub height: u32,
    pub bits: u16,
    pub rows: Vec<u8>,
}

impl Shaped {
    pub fn row_bytes(&self) -> usize {
        (self.width as usize * self.bits as usize).div_ceil(8)
    }
    pub fn row(&self, y: usize) -> &[u8] {
        let n = self.row_bytes();
        &self.rows[y * n..(y + 1) * n]
    }
}

fn luma(p: &Page, i: usize) -> u8 {
    if p.samples == 1 {
        p.data[i]
    } else {
        let (r, g, b) = (p.data[i * 3] as u32, p.data[i * 3 + 1] as u32, p.data[i * 3 + 2] as u32);
        ((r * 299 + g * 587 + b * 114 + 500) / 1000) as u8
    }
}

pub fn shape(p: &Page, pixel_type: u16, threshold: u8) -> Shaped {
    let (w, h) = (p.width as usize, p.height as usize);
    match pixel_type {
        TWPT_BW => {
            let rb = w.div_ceil(8);
            let mut rows = vec![0u8; rb * h];
            for y in 0..h {
                for x in 0..w {
                    if luma(p, y * w + x) >= threshold {
                        rows[y * rb + x / 8] |= 0x80 >> (x % 8);
                    }
                }
            }
            Shaped { width: p.width, height: p.height, bits: 1, rows }
        }
        TWPT_GRAY => Shaped { width: p.width, height: p.height, bits: 8, rows: (0..w * h).map(|i| luma(p, i)).collect() },
        _ => {
            let rows = if p.samples == 3 { p.data.clone() } else { p.data.iter().flat_map(|&v| [v, v, v]).collect() };
            Shaped { width: p.width, height: p.height, bits: 24, rows }
        }
    }
}

/// A device-independent bitmap (header, colour table, bottom-up rows padded to 4 bytes, colour
/// as blue-green-red), the form TWAIN's native transfer hands over.
pub fn dib(s: &Shaped, dpi: f64) -> Vec<u8> {
    let stride = (s.width as usize * s.bits as usize).div_ceil(32) * 4;
    let colours: usize = match s.bits {
        1 => 2,
        8 => 256,
        _ => 0,
    };
    let ppm = (dpi / 0.0254).round() as i32;
    let mut out = Vec::with_capacity(40 + colours * 4 + stride * s.height as usize);
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(s.width as i32).to_le_bytes());
    out.extend_from_slice(&(s.height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&s.bits.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // no compression
    out.extend_from_slice(&((stride * s.height as usize) as u32).to_le_bytes());
    out.extend_from_slice(&ppm.to_le_bytes());
    out.extend_from_slice(&ppm.to_le_bytes());
    out.extend_from_slice(&(colours as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for i in 0..colours {
        let v = if colours == 2 { (i * 255) as u8 } else { i as u8 };
        out.extend_from_slice(&[v, v, v, 0]);
    }
    let rb = s.row_bytes();
    for y in (0..s.height as usize).rev() {
        let row = s.row(y);
        if s.bits == 24 {
            for px in row.chunks_exact(3) {
                out.extend_from_slice(&[px[2], px[1], px[0]]);
            }
        } else {
            out.extend_from_slice(row);
        }
        out.extend(std::iter::repeat_n(0u8, stride - rb));
    }
    out
}

pub fn write_bmp(s: &Shaped, dpi: f64, path: &Path) -> Result<(), String> {
    let d = dib(s, dpi);
    let colours = match s.bits {
        1 => 2,
        8 => 256,
        _ => 0,
    };
    let offset = 14 + 40 + colours * 4;
    let mut out = Vec::with_capacity(14 + d.len());
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((14 + d.len()) as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(offset as u32).to_le_bytes());
    out.extend_from_slice(&d);
    std::fs::write(path, out).map_err(|e| e.to_string())
}

pub fn write_tiff(s: &Shaped, dpi: f64, path: &Path) -> Result<(), String> {
    write_tiff_pages(std::slice::from_ref(s), dpi, path)
}

/// Black and white as grey levels 0 and 255 (for formats without 1-bit pictures).
fn grey_levels(s: &Shaped) -> Vec<u8> {
    let rb = s.row_bytes();
    (0..s.height as usize)
        .flat_map(|y| (0..s.width as usize).map(move |x| (y, x)))
        .map(|(y, x)| if s.rows[y * rb + x / 8] & (0x80 >> (x % 8)) != 0 { 255 } else { 0 })
        .collect()
}

/// One TIFF holding every page (one page for TIFF, all pages so far for multi-page TIFF).
pub fn write_tiff_pages(pages: &[Shaped], dpi: f64, path: &Path) -> Result<(), String> {
    use tiff::encoder::{colortype, Rational, TiffEncoder};
    use tiff::tags::ResolutionUnit;
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = TiffEncoder::new(std::io::BufWriter::new(file)).map_err(|e| e.to_string())?;
    let res = Rational { n: dpi.round().max(1.0) as u32, d: 1 };
    for s in pages {
        let written = if s.bits == 24 {
            let mut im = enc.new_image::<colortype::RGB8>(s.width, s.height).map_err(|e| e.to_string())?;
            im.resolution(ResolutionUnit::Inch, Rational { n: res.n, d: res.d });
            im.write_data(&s.rows)
        } else {
            let grey = if s.bits == 8 { s.rows.clone() } else { grey_levels(s) };
            let mut im = enc.new_image::<colortype::Gray8>(s.width, s.height).map_err(|e| e.to_string())?;
            im.resolution(ResolutionUnit::Inch, Rational { n: res.n, d: res.d });
            im.write_data(&grey)
        };
        written.map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The page as 8-bit samples for JPEG and PNG: (samples, colour).
fn samples(s: &Shaped) -> (Vec<u8>, image::ExtendedColorType) {
    match s.bits {
        24 => (s.rows.clone(), image::ExtendedColorType::Rgb8),
        8 => (s.rows.clone(), image::ExtendedColorType::L8),
        _ => (grey_levels(s), image::ExtendedColorType::L8),
    }
}

pub const JPEG_QUALITY: u8 = 75;

pub fn jpeg_bytes(s: &Shaped, dpi: f64) -> Result<Vec<u8>, String> {
    use image::codecs::jpeg::{JpegEncoder, PixelDensity};
    let (data, colour) = samples(s);
    let mut out = Vec::new();
    let mut enc = JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY);
    let d = dpi.round().clamp(1.0, 65535.0) as u16;
    enc.set_pixel_density(PixelDensity::dpi(d));
    enc.encode(&data, s.width, s.height, colour).map_err(|e| e.to_string())?;
    Ok(out)
}

pub fn write_jpeg(s: &Shaped, dpi: f64, path: &Path) -> Result<(), String> {
    std::fs::write(path, jpeg_bytes(s, dpi)?).map_err(|e| e.to_string())
}

pub fn write_png(s: &Shaped, path: &Path) -> Result<(), String> {
    use image::ImageEncoder;
    let (data, colour) = samples(s);
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    image::codecs::png::PngEncoder::new(std::io::BufWriter::new(file)).write_image(&data, s.width, s.height, colour).map_err(|e| e.to_string())
}

/// A PDF with one page per picture, each page the picture's size at its resolution. Grey and
/// colour pages are stored as JPEG; black-and-white pages as 1-bit pictures.
pub fn write_pdf(pages: &[Shaped], dpi: f64, path: &Path) -> Result<(), String> {
    let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::new();
    let n = pages.len();
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 3 + i * 3)).collect();
    offsets.push(out.len());
    out.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    offsets.push(out.len());
    out.extend_from_slice(format!("2 0 obj\n<< /Type /Pages /Kids [{}] /Count {n} >>\nendobj\n", kids.join(" ")).as_bytes());
    for (i, s) in pages.iter().enumerate() {
        let (page, img, content) = (3 + i * 3, 4 + i * 3, 5 + i * 3);
        let (w, h) = (s.width as f64 * 72.0 / dpi, s.height as f64 * 72.0 / dpi);
        offsets.push(out.len());
        out.extend_from_slice(
            format!("{page} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.2} {h:.2}] /Resources << /XObject << /Im{i} {img} 0 R >> >> /Contents {content} 0 R >>\nendobj\n").as_bytes(),
        );
        let (dict, data) = if s.bits == 1 {
            (format!("/ColorSpace /DeviceGray /BitsPerComponent 1 /Length {}", s.rows.len()), s.rows.clone())
        } else {
            let j = jpeg_bytes(s, dpi)?;
            let cs = if s.bits == 24 { "/DeviceRGB" } else { "/DeviceGray" };
            (format!("/ColorSpace {cs} /BitsPerComponent 8 /Filter /DCTDecode /Length {}", j.len()), j)
        };
        offsets.push(out.len());
        out.extend_from_slice(format!("{img} 0 obj\n<< /Type /XObject /Subtype /Image /Width {} /Height {} {dict} >>\nstream\n", s.width, s.height).as_bytes());
        out.extend_from_slice(&data);
        out.extend_from_slice(b"\nendstream\nendobj\n");
        let draw = format!("q {w:.2} 0 0 {h:.2} 0 0 cm /Im{i} Do Q");
        offsets.push(out.len());
        out.extend_from_slice(format!("{content} 0 obj\n<< /Length {} >>\nstream\n{draw}\nendstream\nendobj\n", draw.len()).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
    for o in &offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).as_bytes());
    std::fs::write(path, out).map_err(|e| e.to_string())
}
