//! The parts of the TWAIN 2.4 interface this driver uses (public specification). Structures are
//! packed on 2-byte boundaries, as twain.h declares them on Windows.

#![allow(dead_code)]

pub const DG_CONTROL: u32 = 0x0001;
pub const DG_IMAGE: u32 = 0x0002;
pub const DF_DS2: u32 = 0x4000_0000;
pub const DF_APP2: u32 = 0x2000_0000;

pub const DAT_NULL: u16 = 0x0000;
pub const DAT_CAPABILITY: u16 = 0x0001;
pub const DAT_EVENT: u16 = 0x0002;
pub const DAT_IDENTITY: u16 = 0x0003;
pub const DAT_PENDINGXFERS: u16 = 0x0005;
pub const DAT_SETUPMEMXFER: u16 = 0x0006;
pub const DAT_SETUPFILEXFER: u16 = 0x0007;
pub const DAT_STATUS: u16 = 0x0008;
pub const DAT_USERINTERFACE: u16 = 0x0009;
pub const DAT_XFERGROUP: u16 = 0x000a;
pub const DAT_ENTRYPOINT: u16 = 0x0403;
pub const DAT_IMAGEINFO: u16 = 0x0101;
pub const DAT_IMAGELAYOUT: u16 = 0x0102;
pub const DAT_IMAGEMEMXFER: u16 = 0x0103;
pub const DAT_IMAGENATIVEXFER: u16 = 0x0104;
pub const DAT_IMAGEFILEXFER: u16 = 0x0105;

pub const MSG_NULL: u16 = 0x0000;
pub const MSG_GET: u16 = 0x0001;
pub const MSG_GETCURRENT: u16 = 0x0002;
pub const MSG_GETDEFAULT: u16 = 0x0003;
pub const MSG_SET: u16 = 0x0006;
pub const MSG_RESET: u16 = 0x0007;
pub const MSG_QUERYSUPPORT: u16 = 0x0008;
pub const MSG_RESETALL: u16 = 0x0a01;
pub const MSG_XFERREADY: u16 = 0x0101;
pub const MSG_CLOSEDSREQ: u16 = 0x0102;
pub const MSG_OPENDS: u16 = 0x0401;
pub const MSG_CLOSEDS: u16 = 0x0402;
pub const MSG_DISABLEDS: u16 = 0x0501;
pub const MSG_ENABLEDS: u16 = 0x0502;
pub const MSG_ENABLEDSUIONLY: u16 = 0x0503;
pub const MSG_PROCESSEVENT: u16 = 0x0601;
pub const MSG_ENDXFER: u16 = 0x0701;
pub const MSG_STOPFEEDER: u16 = 0x0702;

pub const TWRC_SUCCESS: u16 = 0;
pub const TWRC_FAILURE: u16 = 1;
pub const TWRC_CHECKSTATUS: u16 = 2;
pub const TWRC_CANCEL: u16 = 3;
pub const TWRC_DSEVENT: u16 = 4;
pub const TWRC_NOTDSEVENT: u16 = 5;
pub const TWRC_XFERDONE: u16 = 6;

pub const TWCC_SUCCESS: u16 = 0;
pub const TWCC_BUMMER: u16 = 1;
pub const TWCC_LOWMEMORY: u16 = 2;
pub const TWCC_MAXCONNECTIONS: u16 = 4;
pub const TWCC_OPERATIONERROR: u16 = 5;
pub const TWCC_BADVALUE: u16 = 10;
pub const TWCC_SEQERROR: u16 = 11;
pub const TWCC_BADPROTOCOL: u16 = 9;
pub const TWCC_CAPUNSUPPORTED: u16 = 13;
pub const TWCC_CAPBADOPERATION: u16 = 14;

pub const TWON_ARRAY: u16 = 3;
pub const TWON_ENUMERATION: u16 = 4;
pub const TWON_ONEVALUE: u16 = 5;
pub const TWON_RANGE: u16 = 6;

pub const TWTY_INT16: u16 = 0x0001;
pub const TWTY_INT32: u16 = 0x0002;
pub const TWTY_UINT16: u16 = 0x0004;
pub const TWTY_UINT32: u16 = 0x0005;
pub const TWTY_BOOL: u16 = 0x0006;
pub const TWTY_FIX32: u16 = 0x0007;
pub const TWTY_FRAME: u16 = 0x0008;

pub const TWQC_GET: i32 = 0x0001;
pub const TWQC_SET: i32 = 0x0002;
pub const TWQC_GETDEFAULT: i32 = 0x0004;
pub const TWQC_GETCURRENT: i32 = 0x0008;
pub const TWQC_RESET: i32 = 0x0010;

pub const TWMF_HANDLE: u32 = 0x0010;
pub const TWMF_POINTER: u32 = 0x0008;

pub const TWPT_BW: u16 = 0;
pub const TWPT_GRAY: u16 = 1;
pub const TWPT_RGB: u16 = 2;
pub const TWSX_NATIVE: u16 = 0;
pub const TWSX_FILE: u16 = 1;
pub const TWSX_MEMORY: u16 = 2;
pub const TWFF_TIFF: u16 = 0;
pub const TWFF_BMP: u16 = 2;
pub const TWFF_JFIF: u16 = 4;
pub const TWFF_TIFFMULTI: u16 = 6;
pub const TWFF_PNG: u16 = 7;
pub const TWFF_PDF: u16 = 10;
pub const TWFF_PDFA: u16 = 15;
/// File kinds a file transfer can make: TIFF, BMP, JPEG, multi-page TIFF, PNG, PDF, PDF/A.
pub const FILE_FORMATS: [u16; 7] = [TWFF_TIFF, TWFF_BMP, TWFF_JFIF, TWFF_TIFFMULTI, TWFF_PNG, TWFF_PDF, TWFF_PDFA];
pub const TWUN_INCHES: u16 = 0;

// Capabilities.
pub const CAP_XFERCOUNT: u16 = 0x0001;
pub const ICAP_COMPRESSION: u16 = 0x0100;
pub const ICAP_PIXELTYPE: u16 = 0x0101;
pub const ICAP_UNITS: u16 = 0x0102;
pub const ICAP_XFERMECH: u16 = 0x0103;
pub const CAP_FEEDERENABLED: u16 = 0x1002;
pub const CAP_FEEDERLOADED: u16 = 0x1003;
pub const CAP_SUPPORTEDCAPS: u16 = 0x1005;
pub const CAP_AUTOFEED: u16 = 0x1007;
pub const CAP_INDICATORS: u16 = 0x100b;
pub const CAP_PAPERDETECTABLE: u16 = 0x100d;
pub const CAP_UICONTROLLABLE: u16 = 0x100e;
pub const CAP_DEVICEONLINE: u16 = 0x100f;
pub const CAP_DUPLEX: u16 = 0x1012;
pub const CAP_DUPLEXENABLED: u16 = 0x1013;
pub const CAP_ENABLEDSUIONLY: u16 = 0x1014;
pub const ICAP_BRIGHTNESS: u16 = 0x1101;
pub const ICAP_CONTRAST: u16 = 0x1103;
pub const ICAP_IMAGEFILEFORMAT: u16 = 0x110c;
pub const ICAP_PHYSICALWIDTH: u16 = 0x1111;
pub const ICAP_PHYSICALHEIGHT: u16 = 0x1112;
pub const ICAP_FRAMES: u16 = 0x1114;
pub const ICAP_XRESOLUTION: u16 = 0x1118;
pub const ICAP_YRESOLUTION: u16 = 0x1119;
pub const ICAP_BITORDER: u16 = 0x111c;
pub const ICAP_PIXELFLAVOR: u16 = 0x111f;
pub const ICAP_PLANARCHUNKY: u16 = 0x1120;
pub const ICAP_SUPPORTEDSIZES: u16 = 0x1122;
pub const ICAP_THRESHOLD: u16 = 0x1123;
pub const ICAP_BITDEPTH: u16 = 0x112b;
pub const ICAP_UNDEFINEDIMAGESIZE: u16 = 0x112d;

/// Page sizes offered (TWSS_*): none, A4, US Letter, US Legal, A5; in inches.
pub const SIZES: [(u16, f64, f64); 5] = [(0, 8.5, 11.0), (1, 8.27, 11.69), (3, 8.5, 11.0), (4, 8.5, 14.0), (5, 5.83, 8.27)];

#[repr(C, packed(2))]
#[derive(Clone, Copy)]
pub struct Version {
    pub major: u16,
    pub minor: u16,
    pub language: u16,
    pub country: u16,
    pub info: [u8; 34],
}

#[repr(C, packed(2))]
#[derive(Clone, Copy)]
pub struct Identity {
    pub id: u32,
    pub version: Version,
    pub protocol_major: u16,
    pub protocol_minor: u16,
    pub supported_groups: u32,
    pub manufacturer: [u8; 34],
    pub product_family: [u8; 34],
    pub product_name: [u8; 34],
}

#[repr(C, packed(2))]
#[derive(Clone, Copy)]
pub struct UserInterface {
    pub show_ui: u16,
    pub modal_ui: u16,
    pub h_parent: usize,
}

#[repr(C, packed(2))]
#[derive(Clone, Copy)]
pub struct Event {
    pub p_event: usize,
    pub message: u16,
}

#[repr(C, packed(2))]
#[derive(Clone, Copy)]
pub struct PendingXfers {
    pub count: u16,
    pub eoj: u32,
}

#[repr(C, packed(2))]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Frame {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

#[repr(C, packed(2))]
#[derive(Clone, Copy)]
pub struct ImageInfo {
    pub x_resolution: u32,
    pub y_resolution: u32,
    pub image_width: i32,
    pub image_length: i32,
    pub samples_per_pixel: i16,
    pub bits_per_sample: [i16; 8],
    pub bits_per_pixel: i16,
    pub planar: u16,
    pub pixel_type: i16,
    pub compression: u16,
}

#[repr(C, packed(2))]
#[derive(Clone, Copy)]
pub struct ImageLayout {
    pub frame: Frame,
    pub document_number: u32,
    pub page_number: u32,
    pub frame_number: u32,
}

#[repr(C, packed(2))]
#[derive(Clone, Copy)]
pub struct SetupMemXfer {
    pub min_buf_size: u32,
    pub max_buf_size: u32,
    pub preferred: u32,
}

#[repr(C, packed(2))]
#[derive(Clone, Copy)]
pub struct Memory {
    pub flags: u32,
    pub length: u32,
    pub the_mem: usize,
}

#[repr(C, packed(2))]
#[derive(Clone, Copy)]
pub struct ImageMemXfer {
    pub compression: u16,
    pub bytes_per_row: u32,
    pub columns: u32,
    pub rows: u32,
    pub x_offset: u32,
    pub y_offset: u32,
    pub bytes_written: u32,
    pub memory: Memory,
}

#[repr(C, packed(2))]
#[derive(Clone, Copy)]
pub struct SetupFileXfer {
    pub file_name: [u8; 256],
    pub format: u16,
    pub vref_num: i16,
}

#[repr(C, packed(2))]
#[derive(Clone, Copy)]
pub struct Status {
    pub condition_code: u16,
    pub data: u16,
}

#[repr(C, packed(2))]
#[derive(Clone, Copy)]
pub struct Capability {
    pub cap: u16,
    pub con_type: u16,
    pub h_container: usize,
}

pub type DsmEntryFn = unsafe extern "system" fn(*mut Identity, *mut Identity, u32, u16, u16, *mut core::ffi::c_void) -> u16;
pub type MemAllocateFn = unsafe extern "system" fn(u32) -> usize;
pub type MemFreeFn = unsafe extern "system" fn(usize);
pub type MemLockFn = unsafe extern "system" fn(usize) -> *mut core::ffi::c_void;
pub type MemUnlockFn = unsafe extern "system" fn(usize);

#[repr(C, packed(2))]
#[derive(Clone, Copy)]
pub struct EntryPoint {
    pub size: u32,
    pub dsm_entry: Option<DsmEntryFn>,
    pub mem_allocate: Option<MemAllocateFn>,
    pub mem_free: Option<MemFreeFn>,
    pub mem_lock: Option<MemLockFn>,
    pub mem_unlock: Option<MemUnlockFn>,
}

/// TW_FIX32 as it sits in a 32-bit item: whole part in the low half, fraction in the high half.
pub fn fix32(v: f64) -> u32 {
    let n = (v * 65536.0).round() as i64;
    let whole = (n >> 16) as i16;
    let frac = (n & 0xffff) as u16;
    (whole as u16 as u32) | ((frac as u32) << 16)
}

pub fn unfix32(v: u32) -> f64 {
    let whole = (v & 0xffff) as u16 as i16 as f64;
    let frac = (v >> 16) as f64 / 65536.0;
    whole + frac
}

pub fn str32(s: &str) -> [u8; 34] {
    let mut out = [0u8; 34];
    for (o, b) in out.iter_mut().zip(s.bytes().take(33)) {
        *o = b;
    }
    out
}

pub fn item_size(ty: u16) -> usize {
    match ty {
        0 | 3 => 1,
        TWTY_INT16 | TWTY_UINT16 | TWTY_BOOL => 2,
        TWTY_FRAME => 16,
        _ => 4,
    }
}
