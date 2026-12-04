//! Picture work: the built-in test page, the brightness/contrast/threshold rules, blank-page check.

use image::{DynamicImage, GrayImage, Luma, Rgb, RgbImage};

/// A scanned page and the resolution it was scanned at.
#[derive(Clone)]
pub struct Page {
    pub img: DynamicImage,
    pub dpi: u32,
    pub label: String,
}

/// Region chosen on the preview, as fractions of the page (0..1).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Region {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Region {
    pub fn full() -> Self {
        Region { x0: 0.0, y0: 0.0, x1: 1.0, y1: 1.0 }
    }
    pub fn is_full(&self) -> bool {
        self.x0 <= 0.001 && self.y0 <= 0.001 && self.x1 >= 0.999 && self.y1 >= 0.999
    }
    pub fn normalized(&self) -> Self {
        Region {
            x0: self.x0.min(self.x1).clamp(0.0, 1.0),
            y0: self.y0.min(self.y1).clamp(0.0, 1.0),
            x1: self.x0.max(self.x1).clamp(0.0, 1.0),
            y1: self.y0.max(self.y1).clamp(0.0, 1.0),
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Adjust {
    pub brightness: i32, // -1000..1000 (driver range)
    pub auto_brightness: bool,
    pub contrast: i32, // -1000..1000 (driver range)
    pub threshold: u8,
    pub auto_threshold: bool,
    pub invert: bool,
    pub mode: crate::model::ColorMode,
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as f32) / (u32::MAX >> 1) as f32
    }
}

fn fill(img: &mut RgbImage, x0: f32, y0: f32, x1: f32, y1: f32, c: [u8; 3]) {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let ax = (x0 * w).max(0.0) as u32;
    let ay = (y0 * h).max(0.0) as u32;
    let bx = ((x1 * w).min(w)) as u32;
    let by = ((y1 * h).min(h)) as u32;
    for y in ay..by {
        for x in ax..bx {
            img.put_pixel(x, y, Rgb(c));
        }
    }
}

/// Draws a made-up document page so the app can be tried without a scanner.
pub fn sample_page(w_px: u32, h_px: u32, page_no: u32, back_side: bool) -> RgbImage {
    let paper = [251u8, 250, 246];
    let mut img = RgbImage::from_pixel(w_px.max(8), h_px.max(8), Rgb(paper));
    if back_side {
        // An almost empty back side: a faint smudge only, so "Skip if blank" can drop it.
        fill(&mut img, 0.47, 0.95, 0.53, 0.952, [225, 225, 222]);
        return img;
    }
    let mut rng = Rng(0x9E37_79B9 ^ (page_no as u64 * 7919));
    let ink = [52u8, 54, 60];
    // Heading band and title.
    fill(&mut img, 0.08, 0.055, 0.92, 0.105, [36, 86, 150]);
    fill(&mut img, 0.11, 0.07, 0.42, 0.09, [240, 244, 250]);
    fill(&mut img, 0.08, 0.125, 0.40, 0.14, ink);
    // Body text: rows of word blocks.
    fn text_block(img: &mut RgbImage, rng: &mut Rng, top: f32, bottom: f32, left: f32, right: f32) {
        let mut y = top;
        while y + 0.010 < bottom {
            let line_end = if rng.next() < 0.18 { left + (right - left) * (0.35 + 0.4 * rng.next()) } else { right };
            let mut x = left;
            while x < line_end {
                let word = 0.015 + 0.05 * rng.next();
                let end = (x + word).min(line_end);
                fill(img, x, y, end, y + 0.0075, [96, 98, 104]);
                x = end + 0.009;
            }
            y += 0.019;
        }
    }
    text_block(&mut img, &mut rng, 0.165, 0.43, 0.08, 0.92);
    // Picture: sky, sun, hills.
    let (px0, py0, px1, py1) = (0.08f32, 0.46f32, 0.48f32, 0.72f32);
    let (w, h) = (img.width() as f32, img.height() as f32);
    for yy in (py0 * h) as u32..(py1 * h) as u32 {
        let t = (yy as f32 / h - py0) / (py1 - py0);
        for xx in (px0 * w) as u32..(px1 * w) as u32 {
            let u = (xx as f32 / w - px0) / (px1 - px0);
            let mut c = [
                (110.0 + 120.0 * t) as u8,
                (160.0 + 70.0 * t) as u8,
                (225.0 + 20.0 * t) as u8,
            ];
            let (sx, sy) = (u - 0.72, (t - 0.28) * (py1 - py0) * h / ((px1 - px0) * w));
            if sx * sx + sy * sy < 0.012 {
                c = [250, 205, 80];
            }
            let hill1 = 0.62 - 0.25 * (1.0 - ((u - 0.3) * 2.6).abs()).max(0.0);
            let hill2 = 0.78 - 0.18 * (1.0 - ((u - 0.75) * 3.0).abs()).max(0.0);
            if t > hill2 {
                c = [72, 130, 74];
            } else if t > hill1 {
                c = [104, 150, 96];
            }
            img.put_pixel(xx, yy, Rgb(c));
        }
    }
    // Table with a shaded header row.
    let (tx0, ty0, tx1, ty1) = (0.52f32, 0.46f32, 0.92f32, 0.72f32);
    fill(&mut img, tx0, ty0, tx1, ty0 + 0.04, [214, 224, 238]);
    let rows = 6;
    for r in 0..=rows {
        let y = ty0 + (ty1 - ty0) * r as f32 / rows as f32;
        fill(&mut img, tx0, y, tx1, y + 0.0015, [120, 124, 130]);
    }
    for c in 0..=3 {
        let x = tx0 + (tx1 - tx0) * c as f32 / 3.0;
        fill(&mut img, x, ty0, x + 0.0015, ty1, [120, 124, 130]);
    }
    for r in 0..rows {
        for c in 0..3 {
            let cx = tx0 + (tx1 - tx0) * c as f32 / 3.0 + 0.015;
            let cy = ty0 + (ty1 - ty0) * r as f32 / rows as f32 + 0.016;
            let len = 0.04 + 0.05 * rng.next();
            fill(&mut img, cx, cy, cx + len, cy + 0.007, if r == 0 { ink } else { [96, 98, 104] });
        }
    }
    text_block(&mut img, &mut rng, 0.75, 0.90, 0.08, 0.92);
    // Page number in the footer: one short bar per page.
    for i in 0..page_no.min(9) {
        let x = 0.47 + i as f32 * 0.012;
        fill(&mut img, x, 0.94, x + 0.007, 0.948, ink);
    }
    img
}

fn luma(p: &Rgb<u8>) -> u8 {
    ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as u8
}

/// Otsu's method: the grey level that best splits dark ink from light paper.
pub fn otsu(hist: &[u32; 256]) -> u8 {
    let total: u64 = hist.iter().map(|&c| c as u64).sum();
    if total == 0 {
        return 128;
    }
    let sum_all: f64 = hist.iter().enumerate().map(|(i, &c)| i as f64 * c as f64).sum();
    let (mut w_b, mut sum_b, mut best, mut best_t) = (0f64, 0f64, -1f64, 128u8);
    for t in 0..256 {
        w_b += hist[t] as f64;
        if w_b == 0.0 {
            continue;
        }
        let w_f = total as f64 - w_b;
        if w_f == 0.0 {
            break;
        }
        sum_b += t as f64 * hist[t] as f64;
        let m_b = sum_b / w_b;
        let m_f = (sum_all - sum_b) / w_f;
        let between = w_b * w_f * (m_b - m_f) * (m_b - m_f);
        if between > best {
            best = between;
            best_t = t as u8;
        }
    }
    best_t
}

/// Tone curve: optional auto-levels, then brightness shift and contrast around the middle grey.
fn tone_lut(a: &Adjust, hist: &[u32; 256]) -> [u8; 256] {
    let (mut lo, mut hi) = (0f32, 255f32);
    if a.auto_brightness {
        let total: u32 = hist.iter().sum();
        let cut = total / 100; // ignore the darkest and lightest 1 %
        let mut acc = 0;
        for (i, &c) in hist.iter().enumerate() {
            acc += c;
            if acc > cut {
                lo = i as f32;
                break;
            }
        }
        acc = 0;
        for (i, &c) in hist.iter().enumerate().rev() {
            acc += c;
            if acc > cut {
                hi = i as f32;
                break;
            }
        }
        if hi - lo < 16.0 {
            lo = 0.0;
            hi = 255.0;
        }
    }
    // Driver scale -1000..1000 mapped onto the 8-bit range (1000 -> 255).
    let scale = 255.0 / crate::model::TONE_MAX as f32;
    let b = a.brightness.clamp(crate::model::TONE_MIN, crate::model::TONE_MAX) as f32 * scale;
    let c = a.contrast.clamp(crate::model::TONE_MIN, crate::model::TONE_MAX) as f32 * scale;
    let factor = (259.0 * (c + 255.0)) / (255.0 * (259.0 - c));
    let mut lut = [0u8; 256];
    for (i, v) in lut.iter_mut().enumerate() {
        let mut x = (i as f32 - lo) * 255.0 / (hi - lo);
        x += b;
        x = factor * (x - 128.0) + 128.0;
        *v = x.round().clamp(0.0, 255.0) as u8;
    }
    lut
}

/// Applies colour mode, brightness, contrast, threshold and invert to a raw scan.
pub fn process(raw: &RgbImage, a: &Adjust) -> DynamicImage {
    let mut hist = [0u32; 256];
    for p in raw.pixels() {
        hist[luma(p) as usize] += 1;
    }
    let lut = tone_lut(a, &hist);
    match a.mode {
        crate::model::ColorMode::Color => {
            let mut out = raw.clone();
            for p in out.pixels_mut() {
                for ch in 0..3 {
                    let v = lut[p[ch] as usize];
                    p[ch] = if a.invert { 255 - v } else { v };
                }
            }
            DynamicImage::ImageRgb8(out)
        }
        crate::model::ColorMode::Gray => {
            let mut out = GrayImage::new(raw.width(), raw.height());
            for (o, p) in out.pixels_mut().zip(raw.pixels()) {
                let v = lut[luma(p) as usize];
                *o = Luma([if a.invert { 255 - v } else { v }]);
            }
            DynamicImage::ImageLuma8(out)
        }
        crate::model::ColorMode::BlackWhite => {
            let mut toned = GrayImage::new(raw.width(), raw.height());
            let mut h2 = [0u32; 256];
            for (o, p) in toned.pixels_mut().zip(raw.pixels()) {
                let v = lut[luma(p) as usize];
                h2[v as usize] += 1;
                *o = Luma([v]);
            }
            let t = if a.auto_threshold { otsu(&h2) } else { a.threshold };
            for o in toned.pixels_mut() {
                let black = o[0] <= t;
                o[0] = if black != a.invert { 0 } else { 255 };
            }
            DynamicImage::ImageLuma8(toned)
        }
    }
}

/// Share of the page covered by ink; below 0.3 % the page counts as blank.
pub const BLANK_INK_SHARE: f32 = 0.003;

pub fn ink_share(img: &DynamicImage) -> f32 {
    let small = img.thumbnail(400, 400).to_luma8();
    let total = (small.width() * small.height()).max(1) as f32;
    let dark = small.pixels().filter(|p| p[0] < 160).count() as f32;
    // Treat an inverted (mostly black) page the same as a normal one.
    let share = dark / total;
    share.min(1.0 - share)
}

pub fn is_blank(img: &DynamicImage) -> bool {
    ink_share(img) < BLANK_INK_SHARE
}

pub fn crop(img: &DynamicImage, r: Region) -> DynamicImage {
    let r = r.normalized();
    if r.is_full() {
        return img.clone();
    }
    let (w, h) = (img.width() as f32, img.height() as f32);
    let x = (r.x0 * w) as u32;
    let y = (r.y0 * h) as u32;
    let cw = (((r.x1 - r.x0) * w) as u32).max(1);
    let ch = (((r.y1 - r.y0) * h) as u32).max(1);
    img.crop_imm(x, y, cw, ch)
}

pub fn to_color_image(img: &DynamicImage, max_side: u32) -> egui::ColorImage {
    let small = if img.width().max(img.height()) > max_side {
        img.resize(max_side, max_side, image::imageops::FilterType::Triangle)
    } else {
        img.clone()
    };
    let rgba = small.to_rgba8();
    egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw())
}

pub fn mm_to_px(mm: f32, dpi: u32) -> u32 {
    (mm / 25.4 * dpi as f32).round().max(1.0) as u32
}
