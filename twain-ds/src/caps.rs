//! The settings (capabilities) a scanning program can read and change. Ranges and defaults:
//!
//! resolution 1..1200 dpi (default 200), brightness and contrast -1000..1000 (default 0),
//! threshold 0..255 (default 128), bit depths 1/8/24, largest page 8.5 x 14 inches.

use crate::sys::Mem;
use crate::twain::*;

#[derive(Clone, Debug)]
pub enum Kind {
    /// One fixed value.
    One,
    /// One of a list.
    Enum(Vec<u32>),
    /// Within a range (fixed-point numbers compare as numbers).
    Range { min: u32, max: u32, step: u32 },
    /// A list read as a whole.
    Array(Vec<u32>),
    /// Any value except 0 (the page count).
    Any,
}

#[derive(Clone, Debug)]
pub struct Cap {
    pub id: u16,
    pub ty: u16,
    pub kind: Kind,
    pub default: u32,
    pub current: u32,
    pub settable: bool,
    /// The scanning program set it (only those are passed on to ScanBridge).
    pub changed: bool,
}

fn cap(id: u16, ty: u16, kind: Kind, default: u32, settable: bool) -> Cap {
    Cap { id, ty, kind, default, current: default, settable, changed: false }
}

pub const DPI_DEFAULT: f64 = 200.0;
const PHYSICAL_W: f64 = 8.5;
const PHYSICAL_H: f64 = 14.0;

pub struct Caps {
    pub list: Vec<Cap>,
    pub frame: Frame,
}

pub fn letter() -> Frame {
    Frame { left: fix32(0.0), top: fix32(0.0), right: fix32(8.5), bottom: fix32(11.0) }
}

impl Default for Caps {
    fn default() -> Self {
        let b = |v: bool| v as u32;
        let mut list = vec![
            cap(CAP_XFERCOUNT, TWTY_INT16, Kind::Any, 0xFFFF, true),
            cap(ICAP_COMPRESSION, TWTY_UINT16, Kind::Enum(vec![0]), 0, true),
            cap(ICAP_PIXELTYPE, TWTY_UINT16, Kind::Enum(vec![TWPT_BW as u32, TWPT_GRAY as u32, TWPT_RGB as u32]), TWPT_RGB as u32, true),
            cap(ICAP_BITDEPTH, TWTY_UINT16, Kind::Enum(vec![24]), 24, true),
            cap(ICAP_UNITS, TWTY_UINT16, Kind::Enum(vec![0]), 0, true),
            cap(ICAP_XFERMECH, TWTY_UINT16, Kind::Enum(vec![TWSX_NATIVE as u32, TWSX_FILE as u32, TWSX_MEMORY as u32]), TWSX_NATIVE as u32, true),
            cap(ICAP_XRESOLUTION, TWTY_FIX32, Kind::Range { min: fix32(1.0), max: fix32(1200.0), step: fix32(1.0) }, fix32(DPI_DEFAULT), true),
            cap(ICAP_YRESOLUTION, TWTY_FIX32, Kind::Range { min: fix32(1.0), max: fix32(1200.0), step: fix32(1.0) }, fix32(DPI_DEFAULT), true),
            cap(ICAP_BRIGHTNESS, TWTY_FIX32, Kind::Range { min: fix32(-1000.0), max: fix32(1000.0), step: fix32(1.0) }, fix32(0.0), true),
            cap(ICAP_CONTRAST, TWTY_FIX32, Kind::Range { min: fix32(-1000.0), max: fix32(1000.0), step: fix32(1.0) }, fix32(0.0), true),
            cap(ICAP_THRESHOLD, TWTY_FIX32, Kind::Range { min: fix32(0.0), max: fix32(255.0), step: fix32(1.0) }, fix32(128.0), true),
            cap(ICAP_PHYSICALWIDTH, TWTY_FIX32, Kind::One, fix32(PHYSICAL_W), false),
            cap(ICAP_PHYSICALHEIGHT, TWTY_FIX32, Kind::One, fix32(PHYSICAL_H), false),
            cap(ICAP_PLANARCHUNKY, TWTY_UINT16, Kind::Enum(vec![0]), 0, true),
            cap(ICAP_PIXELFLAVOR, TWTY_UINT16, Kind::Enum(vec![0]), 0, true),
            cap(ICAP_BITORDER, TWTY_UINT16, Kind::Enum(vec![1]), 1, true),
            cap(ICAP_IMAGEFILEFORMAT, TWTY_UINT16, Kind::Enum(FILE_FORMATS.iter().map(|&f| f as u32).collect()), TWFF_BMP as u32, true),
            cap(ICAP_SUPPORTEDSIZES, TWTY_UINT16, Kind::Enum(SIZES.iter().map(|s| s.0 as u32).collect()), 0, true),
            cap(ICAP_UNDEFINEDIMAGESIZE, TWTY_BOOL, Kind::One, b(false), false),
            cap(CAP_FEEDERENABLED, TWTY_BOOL, Kind::Enum(vec![0, 1]), b(false), true),
            cap(CAP_FEEDERLOADED, TWTY_BOOL, Kind::One, b(true), false),
            cap(CAP_AUTOFEED, TWTY_BOOL, Kind::Enum(vec![0, 1]), b(true), true),
            cap(CAP_DUPLEX, TWTY_UINT16, Kind::One, 1, false),
            cap(CAP_DUPLEXENABLED, TWTY_BOOL, Kind::Enum(vec![0, 1]), b(false), true),
            cap(CAP_INDICATORS, TWTY_BOOL, Kind::Enum(vec![0, 1]), b(true), true),
            cap(CAP_PAPERDETECTABLE, TWTY_BOOL, Kind::One, b(false), false),
            cap(CAP_UICONTROLLABLE, TWTY_BOOL, Kind::One, b(true), false),
            cap(CAP_DEVICEONLINE, TWTY_BOOL, Kind::One, b(true), false),
            cap(CAP_ENABLEDSUIONLY, TWTY_BOOL, Kind::One, b(false), false),
        ];
        let mut ids: Vec<u32> = list.iter().map(|c| c.id as u32).collect();
        ids.push(ICAP_FRAMES as u32);
        ids.push(CAP_SUPPORTEDCAPS as u32);
        list.push(cap(CAP_SUPPORTEDCAPS, TWTY_UINT16, Kind::Array(ids), 0, false));
        Caps { list, frame: letter() }
    }
}

fn bit_depth(pixel_type: u32) -> u32 {
    match pixel_type as u16 {
        TWPT_BW => 1,
        TWPT_GRAY => 8,
        _ => 24,
    }
}

fn same(ty: u16, a: u32, b: u32) -> bool {
    let mask = if item_size(ty) == 2 { 0xffff } else { 0xffff_ffff };
    if ty == TWTY_FIX32 {
        (unfix32(a) - unfix32(b)).abs() < 0.5
    } else {
        a & mask == b & mask
    }
}

/// A value read from a program's container, with the type it came in.
pub enum Incoming {
    Value(u16, u32),
    Frame(Frame),
}

impl Caps {
    pub fn get(&self, id: u16) -> Option<&Cap> {
        self.list.iter().find(|c| c.id == id)
    }

    fn get_mut(&mut self, id: u16) -> Option<&mut Cap> {
        self.list.iter_mut().find(|c| c.id == id)
    }

    pub fn current(&self, id: u16) -> u32 {
        self.get(id).map(|c| c.current).unwrap_or(0)
    }

    pub fn pixel_type(&self) -> u16 {
        self.current(ICAP_PIXELTYPE) as u16
    }

    pub fn dpi(&self) -> f64 {
        unfix32(self.current(ICAP_XRESOLUTION))
    }

    pub fn threshold(&self) -> u8 {
        unfix32(self.current(ICAP_THRESHOLD)).clamp(0.0, 255.0) as u8
    }

    /// How many pages the program wants (None for all).
    pub fn page_limit(&self) -> Option<u32> {
        let v = self.current(CAP_XFERCOUNT) as u16 as i16;
        (v > 0).then_some(v as u32)
    }

    pub fn supported(&self, id: u16) -> bool {
        id == ICAP_FRAMES || self.get(id).is_some()
    }

    pub fn query_flags(&self, id: u16) -> i32 {
        let gets = TWQC_GET | TWQC_GETCURRENT | TWQC_GETDEFAULT;
        if id == ICAP_FRAMES || self.get(id).map(|c| c.settable).unwrap_or(false) {
            gets | TWQC_SET | TWQC_RESET
        } else {
            gets
        }
    }

    /// Changes a setting. Ok(true) when the value had to be adjusted (TWRC_CHECKSTATUS).
    pub fn set(&mut self, id: u16, v: Incoming) -> Result<bool, u16> {
        if id == ICAP_FRAMES {
            let f = match v {
                Incoming::Frame(f) => f,
                _ => return Err(TWCC_BADVALUE),
            };
            let (l, t, r, bt) = (unfix32(f.left), unfix32(f.top), unfix32(f.right), unfix32(f.bottom));
            if !(r > l && bt > t && l >= 0.0 && t >= 0.0) {
                return Err(TWCC_BADVALUE);
            }
            let (r2, b2) = (r.min(PHYSICAL_W), bt.min(PHYSICAL_H));
            self.frame = Frame { left: f.left, top: f.top, right: fix32(r2), bottom: fix32(b2) };
            if let Some(c) = self.get_mut(ICAP_SUPPORTEDSIZES) {
                c.current = 0;
            }
            return Ok(r2 != r || b2 != bt);
        }
        let Incoming::Value(in_ty, raw) = v else { return Err(TWCC_BADVALUE) };
        let Some(c) = self.get(id).cloned() else { return Err(TWCC_CAPUNSUPPORTED) };
        if !c.settable {
            return Err(TWCC_CAPBADOPERATION);
        }
        // A whole number sent for a fixed-point setting (some programs do) counts as that number.
        let mut value = raw;
        if c.ty == TWTY_FIX32 && in_ty != TWTY_FIX32 {
            let n = if item_size(in_ty) == 2 { raw as u16 as i16 as f64 } else { raw as i32 as f64 };
            value = fix32(n);
        } else if item_size(c.ty) == 2 {
            value &= 0xffff;
        }
        let mut adjusted = false;
        match &c.kind {
            Kind::Enum(list) => {
                if id == ICAP_BITDEPTH {
                    // A bit depth picks the matching colour kind.
                    let pt = match value {
                        1 => TWPT_BW,
                        8 => TWPT_GRAY,
                        24 => TWPT_RGB,
                        _ => return Err(TWCC_BADVALUE),
                    };
                    self.set_raw(ICAP_PIXELTYPE, pt as u32);
                } else if !list.iter().any(|&x| same(c.ty, x, value)) {
                    return Err(TWCC_BADVALUE);
                }
            }
            Kind::Range { min, max, .. } => {
                let (lo, hi, v) = (unfix32(*min), unfix32(*max), unfix32(value));
                if v < lo || v > hi {
                    value = fix32(v.clamp(lo, hi));
                    adjusted = true;
                }
            }
            Kind::Any => {
                if value as u16 == 0 {
                    return Err(TWCC_BADVALUE);
                }
            }
            Kind::One | Kind::Array(_) => return Err(TWCC_CAPBADOPERATION),
        }
        self.set_raw(id, value);
        match id {
            ICAP_PIXELTYPE => self.set_raw(ICAP_BITDEPTH, bit_depth(value)),
            ICAP_SUPPORTEDSIZES => {
                if let Some(&(_, w, h)) = SIZES.iter().find(|s| s.0 as u32 == value) {
                    self.frame = Frame { left: fix32(0.0), top: fix32(0.0), right: fix32(w), bottom: fix32(h) };
                }
            }
            _ => {}
        }
        Ok(adjusted)
    }

    fn set_raw(&mut self, id: u16, value: u32) {
        let depth = (id == ICAP_PIXELTYPE).then(|| bit_depth(value));
        if let Some(c) = self.get_mut(id) {
            c.current = value;
            c.changed = true;
            if id == ICAP_BITDEPTH {
                c.kind = Kind::Enum(vec![value]);
            }
        }
        if let Some(d) = depth {
            if let Some(c) = self.get_mut(ICAP_BITDEPTH) {
                c.kind = Kind::Enum(vec![d]);
                c.current = d;
            }
        }
    }

    pub fn reset(&mut self, id: u16) {
        if id == ICAP_FRAMES {
            self.frame = letter();
            return;
        }
        if let Some(c) = self.get(id).cloned() {
            if c.settable {
                self.set_raw(id, c.default);
                if let Some(c) = self.get_mut(id) {
                    c.changed = false;
                }
            }
        }
    }

    pub fn reset_all(&mut self) {
        *self = Caps::default();
    }

    /// Builds the container a program gets back for MSG_GET / GETCURRENT / GETDEFAULT / RESET.
    pub fn container(&self, id: u16, msg: u16, mem: &Mem) -> Result<(u16, usize), u16> {
        let mut out = Vec::new();
        let put = |out: &mut Vec<u8>, ty: u16, v: u32| match item_size(ty) {
            2 => out.extend_from_slice(&(v as u16).to_le_bytes()),
            _ => out.extend_from_slice(&v.to_le_bytes()),
        };
        let con = if id == ICAP_FRAMES {
            let f = if msg == MSG_GETDEFAULT { letter() } else { self.frame };
            out.extend_from_slice(&TWTY_FRAME.to_le_bytes());
            for v in [f.left, f.top, f.right, f.bottom] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            TWON_ONEVALUE
        } else {
            let c = self.get(id).ok_or(TWCC_CAPUNSUPPORTED)?;
            let one = |out: &mut Vec<u8>, v: u32| {
                out.extend_from_slice(&c.ty.to_le_bytes());
                out.extend_from_slice(&if item_size(c.ty) == 2 { v & 0xffff } else { v }.to_le_bytes());
                TWON_ONEVALUE
            };
            match (msg, &c.kind) {
                (MSG_GETDEFAULT, Kind::Array(_)) | (MSG_GETCURRENT, Kind::Array(_)) | (MSG_GET, Kind::Array(_)) => {
                    let Kind::Array(items) = &c.kind else { unreachable!() };
                    out.extend_from_slice(&c.ty.to_le_bytes());
                    out.extend_from_slice(&(items.len() as u32).to_le_bytes());
                    for &v in items {
                        put(&mut out, c.ty, v);
                    }
                    TWON_ARRAY
                }
                (MSG_GETDEFAULT, _) => one(&mut out, c.default),
                (MSG_GET, Kind::Enum(items)) => {
                    let cur = items.iter().position(|&x| same(c.ty, x, c.current)).unwrap_or(0) as u32;
                    let def = items.iter().position(|&x| same(c.ty, x, c.default)).unwrap_or(0) as u32;
                    out.extend_from_slice(&c.ty.to_le_bytes());
                    out.extend_from_slice(&(items.len() as u32).to_le_bytes());
                    out.extend_from_slice(&cur.to_le_bytes());
                    out.extend_from_slice(&def.to_le_bytes());
                    for &v in items {
                        put(&mut out, c.ty, v);
                    }
                    TWON_ENUMERATION
                }
                (MSG_GET, Kind::Range { min, max, step }) => {
                    out.extend_from_slice(&c.ty.to_le_bytes());
                    for v in [*min, *max, *step, c.default, c.current] {
                        out.extend_from_slice(&v.to_le_bytes());
                    }
                    TWON_RANGE
                }
                _ => one(&mut out, c.current),
            }
        };
        let h = mem.handle_with(&out).ok_or(TWCC_LOWMEMORY)?;
        Ok((con, h))
    }

    /// The settings passed on to ScanBridge in param.ini: the ones the program changed.
    pub fn params(&self) -> String {
        let names = [
            (ICAP_XRESOLUTION, "ICAP_XRESOLUTION"),
            (ICAP_PIXELTYPE, "ICAP_PIXELTYPE"),
            (ICAP_BRIGHTNESS, "ICAP_BRIGHTNESS"),
            (ICAP_CONTRAST, "ICAP_CONTRAST"),
            (ICAP_THRESHOLD, "ICAP_THRESHOLD"),
            (CAP_FEEDERENABLED, "CAP_FEEDERENABLED"),
            (CAP_DUPLEXENABLED, "CAP_DUPLEXENABLED"),
        ];
        let mut s = String::from("[Parameters]\r\n");
        for (id, name) in names {
            if let Some(c) = self.get(id).filter(|c| c.changed) {
                s.push_str(&format!("{name}={}\r\n", c.current));
            }
        }
        s
    }
}

/// Reads the value a program sent in a container (one value, the current item of a list, or the
/// current value of a range).
pub fn read_incoming(con_type: u16, p: *const u8) -> Result<Incoming, u16> {
    unsafe {
        let rd16 = |o: usize| u16::from_le_bytes([*p.add(o), *p.add(o + 1)]);
        let rd32 = |o: usize| u32::from_le_bytes([*p.add(o), *p.add(o + 1), *p.add(o + 2), *p.add(o + 3)]);
        let ty = rd16(0);
        let item_at = |o: usize| -> Incoming {
            if ty == TWTY_FRAME {
                Incoming::Frame(Frame { left: rd32(o), top: rd32(o + 4), right: rd32(o + 8), bottom: rd32(o + 12) })
            } else if item_size(ty) == 2 {
                Incoming::Value(ty, rd16(o) as u32)
            } else {
                Incoming::Value(ty, rd32(o))
            }
        };
        match con_type {
            TWON_ONEVALUE => Ok(item_at(2)),
            TWON_ENUMERATION => {
                let n = rd32(2);
                let cur = rd32(6);
                if cur >= n {
                    return Err(TWCC_BADVALUE);
                }
                Ok(item_at(14 + cur as usize * item_size(ty)))
            }
            TWON_RANGE => Ok(Incoming::Value(ty, rd32(18))),
            TWON_ARRAY if rd32(2) > 0 => Ok(item_at(6)),
            _ => Err(TWCC_BADVALUE),
        }
    }
}
