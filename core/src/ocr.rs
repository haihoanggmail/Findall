//! OCR chạy trên máy: Tesseract (tiến trình riêng) và PDFium (dựng trang PDF scan).
use std::{ffi::c_void, io::{Read, Write}, path::PathBuf, process::{Command, Stdio}, sync::{Mutex, OnceLock}, time::{Duration, Instant}};
static DIR: OnceLock<PathBuf> = OnceLock::new();
static PDF: OnceLock<Option<Mutex<libloading::Library>>> = OnceLock::new();

pub fn init(dir: PathBuf) {
    let s = dir.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    let dir = PathBuf::from(s);
    if dir.join("tessdata/vie.traineddata").exists() { let _ = DIR.set(dir); }
}
pub fn available() -> bool { DIR.get().is_some() }

/// Đưa ảnh qua stdin để không phụ thuộc đường dẫn có dấu tiếng Việt.
pub fn image(bytes: Vec<u8>) -> Option<String> {
    let dir = DIR.get()?;
    let bytes = prepare(&bytes).unwrap_or(bytes);
    let exe = if cfg!(windows) { dir.join("tesseract.exe") } else { "tesseract".into() };
    let mut cmd = Command::new(exe);
    cmd.current_dir(dir).args(["stdin", "stdout", "-l", "vie+eng", "--tessdata-dir", "tessdata", "--psm", "1"])
        .env("OMP_THREAD_LIMIT", "1").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    { use std::os::windows::process::CommandExt; cmd.creation_flags(0x0800_0000); } // không hiện cửa sổ đen
    let mut child = cmd.spawn().ok()?;
    let (mut input, mut output) = (child.stdin.take()?, child.stdout.take()?);
    std::thread::spawn(move || { let _ = input.write_all(&bytes); });
    let reader = std::thread::spawn(move || { let mut s = String::new(); let _ = output.read_to_string(&mut s); s });
    let start = Instant::now();
    while child.try_wait().ok()?.is_none() {
        if start.elapsed() > Duration::from_secs(120) { let _ = child.kill(); return None; }
        std::thread::sleep(Duration::from_millis(50));
    }
    reader.join().ok().filter(|s| !s.trim().is_empty())
}
/// Chuyển xám, kéo giãn tương phản, phóng đôi ảnh nhỏ.
fn prepare(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut img = image::load_from_memory(bytes).ok()?.to_luma8();
    let mut hist = [0u64; 256];
    for p in img.pixels() { hist[p[0] as usize] += 1; }
    let cut = img.pixels().len() as u64 / 100;
    let edge = |order: Vec<usize>| { let mut sum = 0; order.into_iter().find(|&i| { sum += hist[i]; sum > cut }).unwrap_or(0) as f32 };
    let (lo, hi) = (edge((0..256).collect()), edge((0..256).rev().collect()));
    if hi > lo { for p in img.pixels_mut() { p[0] = ((p[0] as f32 - lo) * 255.0 / (hi - lo)).clamp(0.0, 255.0) as u8; } }
    let (w, h) = img.dimensions();
    if w < 1800 && h < 4000 { img = image::imageops::resize(&img, w * 2, h * 2, image::imageops::FilterType::CatmullRom); }
    let mut out = format!("P5\n{} {}\n255\n", img.width(), img.height()).into_bytes();
    out.extend_from_slice(img.as_raw());
    Some(out)
}
fn library() -> Option<&'static Mutex<libloading::Library>> {
    PDF.get_or_init(|| unsafe {
        let name = if cfg!(windows) { "pdfium.dll" } else { "libpdfium.so" };
        let lib = libloading::Library::new(DIR.get()?.join(name)).ok()?;
        lib.get::<unsafe extern "C" fn()>(b"FPDF_InitLibrary\0").ok()?();
        Some(Mutex::new(lib))
    }).as_ref()
}
/// OCR các trang chưa có chữ (tối đa 50 trang). `has_text(i)` cho biết trang i đã có lớp chữ.
pub fn pdf(data: &[u8], has_text: impl Fn(usize) -> bool) -> Vec<(usize, String)> {
    let mut out = vec![];
    let Some(lib) = library() else { return out };
    let lib = lib.lock().unwrap_or_else(|e| e.into_inner());
    macro_rules! f { ($n:literal, $t:ty) => { match unsafe { lib.get::<$t>($n) } { Ok(f) => f, Err(_) => return out } } }
    let load = f!(b"FPDF_LoadMemDocument64\0", unsafe extern "C" fn(*const u8, usize, *const u8) -> *mut c_void);
    let close = f!(b"FPDF_CloseDocument\0", unsafe extern "C" fn(*mut c_void));
    let count = f!(b"FPDF_GetPageCount\0", unsafe extern "C" fn(*mut c_void) -> i32);
    let page = f!(b"FPDF_LoadPage\0", unsafe extern "C" fn(*mut c_void, i32) -> *mut c_void);
    let close_page = f!(b"FPDF_ClosePage\0", unsafe extern "C" fn(*mut c_void));
    let width = f!(b"FPDF_GetPageWidthF\0", unsafe extern "C" fn(*mut c_void) -> f32);
    let height = f!(b"FPDF_GetPageHeightF\0", unsafe extern "C" fn(*mut c_void) -> f32);
    let create = f!(b"FPDFBitmap_Create\0", unsafe extern "C" fn(i32, i32, i32) -> *mut c_void);
    let fill = f!(b"FPDFBitmap_FillRect\0", unsafe extern "C" fn(*mut c_void, i32, i32, i32, i32, std::ffi::c_ulong) -> i32);
    let render = f!(b"FPDF_RenderPageBitmap\0", unsafe extern "C" fn(*mut c_void, *mut c_void, i32, i32, i32, i32, i32, i32));
    let buffer = f!(b"FPDFBitmap_GetBuffer\0", unsafe extern "C" fn(*mut c_void) -> *const u8);
    let stride = f!(b"FPDFBitmap_GetStride\0", unsafe extern "C" fn(*mut c_void) -> i32);
    let destroy = f!(b"FPDFBitmap_Destroy\0", unsafe extern "C" fn(*mut c_void));
    // an toàn: con trỏ chỉ dùng trong lúc giữ khóa và `data` còn sống
    unsafe {
        let doc = load(data.as_ptr(), data.len(), std::ptr::null());
        if doc.is_null() { return out; }
        for i in (0..count(doc).max(0) as usize).filter(|i| !has_text(*i)).take(50) {
            let p = page(doc, i as i32);
            if p.is_null() { continue; }
            let (pw, ph) = (width(p), height(p));
            let scale = (300.0 / 72.0f32).min(3500.0 / pw.max(ph).max(1.0));
            let (w, h) = ((pw * scale) as i32, (ph * scale) as i32);
            let bm = if w > 0 && h > 0 { create(w, h, 0) } else { std::ptr::null_mut() };
            if !bm.is_null() {
                fill(bm, 0, 0, w, h, 0xFFFF_FFFF);
                render(bm, p, 0, 0, w, h, 0, 0);
                let (buf, row) = (buffer(bm), stride(bm) as usize);
                let mut pgm = format!("P5\n{w} {h}\n255\n").into_bytes();
                for y in 0..h as usize {
                    let line = std::slice::from_raw_parts(buf.add(y * row), w as usize * 4);
                    pgm.extend(line.chunks(4).map(|c| ((c[0] as u32 * 11 + c[1] as u32 * 59 + c[2] as u32 * 30) / 100) as u8));
                }
                destroy(bm);
                if let Some(t) = image(pgm) { out.push((i, t)); }
            }
            close_page(p);
        }
        close(doc);
    }
    out
}
