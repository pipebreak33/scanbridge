//! Plays a scanning program (like an Access database with a TWAIN control) talking to the driver
//! through the TWAIN manager: settings, the "pages ready" event, and all three transfer kinds.

use super::*;

unsafe fn call<T: Copy>(dg: u32, dat: u16, msg: u16, v: &mut T) -> u16 {
    let mut app = identity(7);
    DS_Entry(&mut app, dg, dat, msg, v as *mut T as *mut c_void)
}

unsafe fn cap_get(id: u16, msg: u16) -> (u16, Vec<u8>) {
    let mut c = Capability { cap: id, con_type: 0, h_container: 0 };
    assert_eq!(call(DG_CONTROL, DAT_CAPABILITY, msg, &mut c), TWRC_SUCCESS, "get cap {id:#x}");
    let h = c.h_container;
    let p = h as *const u8;
    // Read only what that kind of container holds (its header for a list).
    let len = match c.con_type {
        TWON_RANGE => 22,
        TWON_ARRAY | TWON_ONEVALUE => 6,
        _ => 14,
    };
    let bytes = std::slice::from_raw_parts(p, len).to_vec();
    (c.con_type, bytes)
}

unsafe fn cap_set_one(id: u16, ty: u16, value: u32) -> u16 {
    let mut buf = ty.to_le_bytes().to_vec();
    buf.extend_from_slice(&value.to_le_bytes());
    let h = Mem::default().handle_with(&buf).unwrap();
    let mut c = Capability { cap: id, con_type: TWON_ONEVALUE, h_container: h };
    call(DG_CONTROL, DAT_CAPABILITY, MSG_SET, &mut c)
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

unsafe fn event() -> (u16, u16) {
    let msg = WinMsg { hwnd: 0, message: sys::WM_SCANBRIDGE_READY };
    let mut ev = twain::Event { p_event: &msg as *const WinMsg as usize, message: 0 };
    let rc = call(DG_CONTROL, DAT_EVENT, MSG_PROCESSEVENT, &mut ev);
    (rc, ev.message)
}

fn grey_page(w: u32, h: u32) -> Page {
    Page { width: w, height: h, samples: 1, data: (0..w * h).map(|i| (i * 37 % 256) as u8).collect() }
}

#[test]
fn a_scanning_program_gets_its_pages() {
    unsafe {
        // The program lists the scanners: the driver says who it is.
        let mut id = identity(0);
        id.product_name = [0; 34];
        assert_eq!(call(DG_CONTROL, DAT_IDENTITY, MSG_GET, &mut id), TWRC_SUCCESS);
        assert_eq!(&id.product_name[..10], b"ScanBridge");
        assert_eq!(std::mem::size_of::<Identity>(), 156);

        let mut me = identity(42);
        assert_eq!(call(DG_CONTROL, DAT_IDENTITY, MSG_OPENDS, &mut me), TWRC_SUCCESS);

        // Resolution: 1..1200, default 200.
        let (con, b) = cap_get(ICAP_XRESOLUTION, MSG_GET);
        assert_eq!(con, TWON_RANGE);
        assert_eq!(u16_at(&b, 0), TWTY_FIX32);
        assert_eq!(unfix32(u32_at(&b, 2)), 1.0);
        assert_eq!(unfix32(u32_at(&b, 6)), 1200.0);
        assert_eq!(unfix32(u32_at(&b, 14)), 200.0);
        assert_eq!(cap_set_one(ICAP_XRESOLUTION, TWTY_FIX32, fix32(300.0)), TWRC_SUCCESS);
        let (_, b) = cap_get(ICAP_XRESOLUTION, MSG_GETCURRENT);
        assert_eq!(unfix32(u32_at(&b, 2)), 300.0);
        // A value out of range is brought into range and said so.
        assert_eq!(cap_set_one(ICAP_BRIGHTNESS, TWTY_FIX32, fix32(5000.0)), TWRC_CHECKSTATUS);

        // Grey pages: the bit depth follows.
        assert_eq!(cap_set_one(ICAP_PIXELTYPE, TWTY_UINT16, TWPT_GRAY as u32), TWRC_SUCCESS);
        let (_, b) = cap_get(ICAP_BITDEPTH, MSG_GETCURRENT);
        assert_eq!(u16_at(&b, 2), 8);
        assert_eq!(cap_set_one(ICAP_PIXELTYPE, TWTY_UINT16, 9), TWRC_FAILURE);
        let (con, b) = cap_get(CAP_SUPPORTEDCAPS, MSG_GET);
        assert_eq!(con, TWON_ARRAY);
        assert!(u32_at(&b, 2) > 20);
        assert!(DS.lock().unwrap().as_ref().unwrap().caps.params().contains(&format!("ICAP_XRESOLUTION={}", fix32(300.0))));

        // ScanBridge was started and handed back two pages (started by hand here).
        let generation = {
            let mut g = DS.lock().unwrap();
            let ds = g.as_mut().unwrap();
            ds.state = 5;
            ds.generation += 1;
            ds.generation
        };
        event_before_pages();
        deliver(generation, vec![grey_page(10, 5), grey_page(7, 3)]);
        assert_eq!(event(), (TWRC_DSEVENT, MSG_XFERREADY));

        // Page 1 as a Windows bitmap.
        let mut info: ImageInfo = std::mem::zeroed();
        assert_eq!(call(DG_IMAGE, DAT_IMAGEINFO, MSG_GET, &mut info), TWRC_SUCCESS);
        assert_eq!((info.image_width, info.image_length, info.bits_per_pixel), (10, 5, 8));
        assert_eq!(unfix32(info.x_resolution), 300.0);
        let mut h: usize = 0;
        assert_eq!(call(DG_IMAGE, DAT_IMAGENATIVEXFER, MSG_GET, &mut h), TWRC_XFERDONE);
        let dib = std::slice::from_raw_parts(h as *const u8, 40 + 1024 + 12 * 5);
        assert_eq!(u32_at(dib, 4), 10);
        assert_eq!(u32_at(dib, 8), 5);
        assert_eq!(u16_at(dib, 14), 8);
        // Bottom-up: the first stored row is the page's last row.
        let page = grey_page(10, 5);
        assert_eq!(&dib[40 + 1024..40 + 1024 + 10], &page.data[40..50]);
        let mut px = PendingXfers { count: 9, eoj: 0 };
        assert_eq!(call(DG_CONTROL, DAT_PENDINGXFERS, MSG_ENDXFER, &mut px), TWRC_SUCCESS);
        assert_eq!({ px.count }, 1);

        // Page 2 in pieces of two rows.
        let mut setup: SetupMemXfer = std::mem::zeroed();
        assert_eq!(call(DG_CONTROL, DAT_SETUPMEMXFER, MSG_GET, &mut setup), TWRC_SUCCESS);
        assert_eq!({ setup.min_buf_size }, 7);
        let mut buf = vec![0u8; 14];
        let mut got = Vec::new();
        loop {
            let mut x = ImageMemXfer { compression: 0, bytes_per_row: 0, columns: 0, rows: 0, x_offset: 0, y_offset: 0, bytes_written: 0, memory: Memory { flags: TWMF_POINTER, length: 14, the_mem: buf.as_mut_ptr() as usize } };
            let rc = call(DG_IMAGE, DAT_IMAGEMEMXFER, MSG_GET, &mut x);
            got.extend_from_slice(&buf[..x.bytes_written as usize]);
            if rc == TWRC_XFERDONE {
                break;
            }
            assert_eq!(rc, TWRC_SUCCESS);
        }
        assert_eq!(got, grey_page(7, 3).data);
        assert_eq!(call(DG_CONTROL, DAT_PENDINGXFERS, MSG_ENDXFER, &mut px), TWRC_SUCCESS);
        assert_eq!({ px.count }, 0);

        // Everything delivered: the program is asked to close the driver.
        assert_eq!(event(), (TWRC_DSEVENT, MSG_CLOSEDSREQ));

        // A second scan into one PDF file: both pages end up in it.
        let pdf = std::env::temp_dir().join(format!("scanbridge-ds-flow-{}.pdf", std::process::id()));
        let mut file = SetupFileXfer { file_name: [0; 256], format: TWFF_PDF, vref_num: 0 };
        for (o, b) in file.file_name.iter_mut().zip(pdf.to_string_lossy().bytes()) {
            *o = b;
        }
        assert_eq!(call(DG_CONTROL, DAT_SETUPFILEXFER, MSG_SET, &mut file), TWRC_SUCCESS);
        let generation = {
            let mut g = DS.lock().unwrap();
            let ds = g.as_mut().unwrap();
            ds.generation += 1;
            ds.generation
        };
        deliver(generation, vec![grey_page(10, 5), grey_page(7, 3)]);
        assert_eq!(event(), (TWRC_DSEVENT, MSG_XFERREADY));
        for left in [1, 0] {
            let mut nothing = 0u8;
            assert_eq!(call(DG_IMAGE, DAT_IMAGEFILEXFER, MSG_GET, &mut nothing), TWRC_XFERDONE);
            assert_eq!(call(DG_CONTROL, DAT_PENDINGXFERS, MSG_ENDXFER, &mut px), TWRC_SUCCESS);
            assert_eq!({ px.count }, left);
        }
        let text = String::from_utf8_lossy(&std::fs::read(&pdf).unwrap()).into_owned();
        assert!(text.contains("/Count 2"));
        let _ = std::fs::remove_file(&pdf);
        assert_eq!(event(), (TWRC_DSEVENT, MSG_CLOSEDSREQ));

        let mut ui =UserInterface { show_ui: 1, modal_ui: 0, h_parent: 0 };
        assert_eq!(call(DG_CONTROL, DAT_USERINTERFACE, MSG_DISABLEDS, &mut ui), TWRC_SUCCESS);
        let mut nothing = 0u8;
        assert_eq!(call(DG_CONTROL, DAT_IDENTITY, MSG_CLOSEDS, &mut nothing), TWRC_SUCCESS);
        assert!(DS.lock().unwrap().is_none());
    }
}

/// Before the pages arrive, the program's other messages pass by untouched.
unsafe fn event_before_pages() -> (u16, u16) {
    let other = WinMsg { hwnd: 99, message: 0x0200 };
    let mut ev = twain::Event { p_event: &other as *const WinMsg as usize, message: 0 };
    let rc = call(DG_CONTROL, DAT_EVENT, MSG_PROCESSEVENT, &mut ev);
    assert_eq!(rc, TWRC_NOTDSEVENT);
    (rc, ev.message)
}

#[test]
fn black_and_white_bitmap_and_files() {
    let p = Page { width: 9, height: 2, samples: 3, data: (0..18).flat_map(|i| if i % 2 == 0 { [255, 255, 255] } else { [0, 0, 0] }).collect() };
    let s = image::shape(&p, TWPT_BW, 128);
    assert_eq!(s.row_bytes(), 2);
    assert_eq!(s.row(0), &[0b1010_1010, 0b1000_0000]);
    let d = image::dib(&s, 200.0);
    assert_eq!(u16::from_le_bytes([d[14], d[15]]), 1);
    assert_eq!(&d[40..48], &[0, 0, 0, 0, 255, 255, 255, 0]);
    let dir = std::env::temp_dir().join(format!("scanbridge-ds-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    image::write_bmp(&s, 200.0, &dir.join("p.bmp")).unwrap();
    image::write_tiff(&image::shape(&p, TWPT_RGB, 128), 200.0, &dir.join("p.tif")).unwrap();
    let back = image::read_pages(&dir.join("p.tif")).unwrap();
    assert_eq!((back.len(), back[0].width, back[0].samples), (1, 9, 3));
    assert_eq!(back[0].data, p.data);
    let bmp = std::fs::read(dir.join("p.bmp")).unwrap();
    assert_eq!(&bmp[..2], b"BM");

    // ScanBridge's hand-off: several pages, grey and colour, LZW-compressed.
    {
        use tiff::encoder::{colortype, Compression, TiffEncoder};
        let f = std::fs::File::create(dir.join("pages.tiff")).unwrap();
        let mut enc = TiffEncoder::new(f).unwrap().with_compression(Compression::Lzw);
        enc.write_image::<colortype::Gray8>(10, 5, &grey_page(10, 5).data).unwrap();
        enc.write_image::<colortype::RGB8>(9, 2, &p.data).unwrap();
    }
    let pages = image::read_pages(&dir.join("pages.tiff")).unwrap();
    assert_eq!(pages.len(), 2);
    assert_eq!((pages[0].samples, &pages[0].data), (1, &grey_page(10, 5).data));
    assert_eq!((pages[1].samples, &pages[1].data), (3, &p.data));
    let _ = std::fs::remove_dir_all(dir);
}

/// Programs that ask for a JPEG, PNG, PDF or multi-page TIFF file get one.
#[test]
fn every_file_format_is_written() {
    let colour = Page { width: 40, height: 30, samples: 3, data: (0..40 * 30 * 3).map(|i| (i * 7 % 256) as u8).collect() };
    let dir = std::env::temp_dir().join(format!("scanbridge-ds-formats-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (pt, name) in [(TWPT_RGB, "rgb"), (TWPT_GRAY, "grey"), (TWPT_BW, "bw")] {
        let s = image::shape(&colour, pt, 128);
        let jpg = dir.join(format!("{name}.jpg"));
        image::write_jpeg(&s, 300.0, &jpg).unwrap();
        let b = std::fs::read(&jpg).unwrap();
        assert_eq!(&b[..3], &[0xFF, 0xD8, 0xFF], "{name} jpeg");
        let png = dir.join(format!("{name}.png"));
        image::write_png(&s, &png).unwrap();
        assert_eq!(&std::fs::read(&png).unwrap()[1..4], b"PNG", "{name} png");
        let pdf = dir.join(format!("{name}.pdf"));
        image::write_pdf(&[s.clone(), s.clone()], 300.0, &pdf).unwrap();
        let text = String::from_utf8_lossy(&std::fs::read(&pdf).unwrap()).into_owned();
        assert!(text.starts_with("%PDF-") && text.trim_end().ends_with("%%EOF"), "{name} pdf");
        assert!(text.contains("/Count 2"), "{name} pdf has two pages");
        let multi = dir.join(format!("{name}.tif"));
        image::write_tiff_pages(&[s.clone(), s.clone(), s], 300.0, &multi).unwrap();
        assert_eq!(image::read_pages(&multi).unwrap().len(), 3, "{name} multi-page tiff");
    }
    let _ = std::fs::remove_dir_all(dir);
}
