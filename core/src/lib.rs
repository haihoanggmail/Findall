mod doc;
mod extract;
pub mod ocr;
mod settings;
pub use settings::*;
mod search;
mod tools;
pub use search::*;
pub use tools::*;
use rusqlite::{params, Connection, Result};
use std::collections::HashSet;
use std::{path::Path, time::UNIX_EPOCH};
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

pub fn norm(s: &str) -> String {
    s.nfd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase)
        .map(|c| if c == 'đ' { 'd' } else { c }).collect()
}
fn words(s: &str) -> Vec<String> {
    norm(s).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}
pub fn open(db: &Path) -> Result<Connection> {
    let c = Connection::open(db)?;
    c.busy_timeout(std::time::Duration::from_secs(30))?;
    c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;")?;
    let version: i64 = c.query_row("PRAGMA user_version", [], |x| x.get(0))?;
    if version < 2 { migrate(&c)?; }
    if version < 3 {
        // bản 3: cài đặt; đọc lại các file trước đây chỉ có tên (.doc, UTF-16, ảnh)
        c.execute_batch("BEGIN IMMEDIATE;
            CREATE TABLE IF NOT EXISTS settings(k TEXT PRIMARY KEY, v TEXT);
            UPDATE files SET mtime=0 WHERE readable=0;
            PRAGMA user_version=3; COMMIT;")?;
    }
    Ok(c)
}
/// Bản 2: thêm chỉ mục theo file (doc) và đánh dấu đọc lại mọi file để lấy ngày, số, đầu trang.
fn migrate(c: &Connection) -> Result<()> {
    c.execute_batch("BEGIN IMMEDIATE;")?;
    let version: i64 = c.query_row("PRAGMA user_version", [], |x| x.get(0))?;
    if version >= 2 { return c.execute_batch("COMMIT;"); }
    let done = c.execute_batch("
      CREATE TABLE IF NOT EXISTS files(id INTEGER PRIMARY KEY, root TEXT, path TEXT UNIQUE, name TEXT, size INT, mtime INT, readable INT);
      CREATE TABLE IF NOT EXISTS seg(id INTEGER PRIMARY KEY, file_id INT REFERENCES files(id) ON DELETE CASCADE, loc TEXT, body TEXT);
      CREATE TABLE IF NOT EXISTS history(q TEXT PRIMARY KEY, at TEXT);
      CREATE TABLE IF NOT EXISTS log(id INTEGER PRIMARY KEY, at TEXT, msg TEXT);
      CREATE INDEX IF NOT EXISTS seg_file ON seg(file_id);
      CREATE VIRTUAL TABLE IF NOT EXISTS fts USING fts5(n);
      CREATE VIRTUAL TABLE IF NOT EXISTS doc USING fts5(n, prefix='3 4 5 6');
      CREATE VIRTUAL TABLE IF NOT EXISTS terms USING fts5vocab(doc, row);
      CREATE TRIGGER IF NOT EXISTS seg_del AFTER DELETE ON seg BEGIN DELETE FROM fts WHERE rowid=old.id; END;
      CREATE TRIGGER IF NOT EXISTS file_del AFTER DELETE ON files BEGIN DELETE FROM doc WHERE rowid=old.id; END;
      DELETE FROM doc;
      INSERT INTO doc(rowid,n) SELECT s.file_id, group_concat(fts.n,' ') FROM seg s JOIN fts ON fts.rowid=s.id GROUP BY s.file_id;
      UPDATE files SET mtime=0;
      PRAGMA user_version=2;
      COMMIT;");
    if done.is_err() { c.execute_batch("ROLLBACK;").ok(); }
    done
}
/// File OneDrive/Google Drive chỉ có trên mạng: đọc sẽ làm máy tải về.
#[cfg(windows)]
fn online_only(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    // OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS
    m.file_attributes() & (0x1000 | 0x0004_0000 | 0x0040_0000) != 0
}
#[cfg(not(windows))]
fn online_only(_: &std::fs::Metadata) -> bool { false }
#[derive(serde::Serialize, Debug, Default)]
pub struct Report { pub indexed: u32, pub unchanged: u32, pub name_only: u32, pub removed: u32, pub errors: u32 }

pub fn index(c: &mut Connection, root: &Path, progress: &mut dyn FnMut(u32, &str)) -> std::result::Result<Report, String> {
    let e = |x: rusqlite::Error| x.to_string();
    std::fs::read_dir(root).map_err(|x| format!("Không mở được thư mục: {x}"))?; // nguồn ngoại tuyến: giữ chỉ mục
    // Không canonicalize: trên Windows sẽ sinh tiền tố \\?\ trong đường dẫn.
    let key = root.to_string_lossy().to_string();
    let cfg = settings(c).map_err(e)?;
    let ocr = cfg.ocr && ocr::available();
    let skip: Vec<String> = cfg.exclude.lines().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty()).collect();
    // nguồn lồng nhau: không quét thư mục con của nguồn đã có; thêm thư mục cha thì gộp nguồn con vào
    for other in sources(c).map_err(e)? {
        if other == key { continue; }
        if root.starts_with(&other) { return Err(format!("Thư mục này đã nằm trong nguồn {other}")); }
        if Path::new(&other).starts_with(root) { c.execute("UPDATE files SET root=?1 WHERE root=?2", params![key, other]).map_err(e)?; }
    }
    let (mut r, mut seen) = (Report::default(), HashSet::new());
    log(c, &format!("Bắt đầu quét {key}")).map_err(e)?;
    let (mut failed, mut unknown, mut n) = (Vec::<std::path::PathBuf>::new(), false, 0u32);
    let mut todo = vec![];
    let mut batch: Option<(std::time::Instant, u32)> = None;
    if !c.is_autocommit() { c.execute_batch("ROLLBACK").map_err(e)?; }
    let walk = walkdir::WalkDir::new(&root).into_iter().filter_entry(|x| x.depth() == 0
        || (!matches!(x.file_name().to_str(), Some("$RECYCLE.BIN" | "System Volume Information"))
            // loại trừ theo tên (node_modules) hoặc đường dẫn đầy đủ
            && !skip.iter().any(|s| x.file_name().to_string_lossy().to_lowercase() == *s || x.path().to_string_lossy().to_lowercase() == *s)));
    for item in walk {
        let item = match item {
            Ok(i) => i,
            Err(x) => {
                r.errors += 1;
                match x.path() { Some(p) => failed.push(p.to_path_buf()), None => unknown = true }
                log(c, &format!("Không truy cập được: {x}")).map_err(e)?;
                continue;
            }
        };
        if !item.file_type().is_file() || item.file_name().to_string_lossy().starts_with("~$") { continue; }
        let Ok(m) = item.metadata() else { r.errors += 1; continue };
        let path = item.path().to_string_lossy().to_string();
        let mtime = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as i64);
        seen.insert(path.clone());
        let old: Option<(i64, i64, bool)> = c.query_row("SELECT size,mtime,readable FROM files WHERE path=?1", [&path], |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?))).ok();
        n += 1;
        if n % 500 == 0 { progress(n, &path) }
        if old.is_some_and(|o| o.0 == m.len() as i64 && o.1 == mtime) { r.unchanged += 1; continue; }
        let name = item.file_name().to_string_lossy().to_string();
        let had = old.is_some_and(|o| o.2);
        // file đã có nội dung giữ nguyên cho tới khi đọc lại thành công
        if !had {
            if batch.is_none() { c.execute_batch("BEGIN").map_err(e)?; batch = Some((std::time::Instant::now(), 0)); }
            save(c, &key, &path, &name, m.len() as i64, 0, None).map_err(e)?;
        }
        // chốt lô sớm để không giữ khóa ghi lâu (ổ mạng chậm)
        if let Some((start, count)) = &mut batch {
            *count += 1;
            if *count >= 500 || start.elapsed().as_millis() > 200 { c.execute_batch("COMMIT").map_err(e)?; batch = None; }
        }
        if online_only(&m) { r.name_only += 1; continue; }
        todo.push((item.into_path(), path, name, m.len() as i64, mtime, had));
    }
    if batch.is_some() { c.execute_batch("COMMIT").map_err(e)?; }
    // tài liệu đọc nhanh trước, PDF rồi đến ảnh sau cùng
    todo.sort_by_key(|t| match t.2.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
        "pdf" => 1, "jpg" | "jpeg" | "png" | "tif" | "tiff" | "bmp" | "webp" => 2, _ => 0 });
    let total = todo.len();
    for (i, (file, path, name, size, mtime, had)) in todo.into_iter().enumerate() {
        progress(i as u32 + 1, &format!("(đọc nội dung, tổng {total}) {path}"));
        if let Err(x) = std::fs::File::open(&file) {
            log(c, &format!("Không mở được {path}: {x}")).map_err(e)?;
            if had { r.errors += 1 } else { r.name_only += 1 }
            continue;
        }
        // file mới: ghi mtime trước khi đọc, để file làm ứng dụng sập không bị đọc lại mãi
        if !had { c.execute("UPDATE files SET mtime=?1 WHERE path=?2", params![mtime, path]).map_err(e)?; }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || { let _ = tx.send(std::panic::catch_unwind(|| extract::extract(&file, ocr)).unwrap_or(None)); });
        let segs = rx.recv_timeout(std::time::Duration::from_secs(900)).unwrap_or(None);
        match segs {
            Some(s) => { r.indexed += 1; save(c, &key, &path, &name, size, mtime, Some(s)).map_err(e)?; }
            None if had => { r.errors += 1; log(c, &format!("Chưa đọc lại được, giữ bản cũ: {path}")).map_err(e)?; }
            None => r.name_only += 1,
        }
    }
    if !unknown { // giữ lại mục nằm trong thư mục không đọc được
        let old: Vec<String> = c.prepare("SELECT path FROM files WHERE root=?1").map_err(e)?
            .query_map([&key], |x| x.get(0)).map_err(e)?.collect::<Result<_>>().map_err(e)?;
        for p in old.into_iter().filter(|p| !seen.contains(p) && !failed.iter().any(|f| Path::new(p).starts_with(f))) {
            r.removed += c.execute("DELETE FROM files WHERE path=?1", [p]).map_err(e)? as u32;
        }
    }
    log(c, &format!("Quét xong {key}: đọc mới {}, không đổi {}, chỉ có tên {}, đã gỡ {}, lỗi {}", r.indexed, r.unchanged, r.name_only, r.removed, r.errors)).map_err(e)?;
    Ok(r)
}
fn save(c: &mut Connection, root: &str, path: &str, name: &str, size: i64, mtime: i64, segs: Option<Vec<extract::Seg>>) -> Result<()> {
    let tx = c.savepoint()?;
    tx.execute("DELETE FROM files WHERE path=?1", [path])?;
    tx.execute("INSERT INTO files(root,path,name,size,mtime,readable) VALUES(?1,?2,?3,?4,?5,?6)", params![root, path, name, size, mtime, segs.is_some()])?;
    let id = tx.last_insert_rowid();
    let mut all = String::new();
    for (loc, body) in std::iter::once(("Tên file".to_string(), name.to_string())).chain(segs.unwrap_or_default()) {
        let w = words(&body).join(" ");
        tx.execute("INSERT INTO seg(file_id,loc,body) VALUES(?1,?2,?3)", params![id, loc, body])?;
        tx.execute("INSERT INTO fts(rowid,n) VALUES(?1,?2)", params![tx.last_insert_rowid(), w])?;
        all.push_str(&w); all.push(' ');
    }
    tx.execute("INSERT INTO doc(rowid,n) VALUES(?1,?2)", params![id, all])?;
    tx.commit()
}
/// Lần đầu dùng OCR đóng sẵn: đọc lại PDF, ảnh và file mới chỉ có tên.
pub fn refresh_for_ocr(c: &Connection) -> Result<()> {
    let done: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM settings WHERE k='ocr_bundled')", [], |x| x.get(0))?;
    if done || !ocr::available() { return Ok(()); }
    c.execute_batch("UPDATE files SET mtime=0 WHERE readable=0 OR lower(name) GLOB '*.pdf';
        INSERT INTO settings(k,v) VALUES('ocr_bundled','1');")
}
#[cfg(test)]
mod tests {
    use super::*;
    fn q(c: &Connection, s: &str) -> Vec<FileHit> { search(c, s, &Options::default()).unwrap() }
    #[test]
    fn end_to_end() {
        let d = std::env::temp_dir().join(format!("findall-test-{}", std::process::id()));
        let src = d.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a.txt"), "Hợp đồng bảo trì HD-001\nĐiều khoản thanh toán").unwrap();
        std::fs::write(src.join("b.txt"), "HD-002 phụ lục 001\nBaoCaoThang\n1.500.000 đồng").unwrap();
        std::fs::write(src.join("anh_scan.jpg"), [0u8; 4]).unwrap();
        let mut c = open(&d.join("i.db")).unwrap();
        assert_eq!(index(&mut c, &src, &mut |_, _| {}).unwrap().indexed, 2);
        let h = q(&c, "hop dong thanh toan");
        assert_eq!((h.len(), h[0].fuzzy, h[0].matches.len()), (1, false, 2));
        assert_eq!(q(&c, "HD-001").len(), 1);
        assert_eq!(q(&c, "baocao").len(), 1);
        assert_eq!(q(&c, "1.500.000").len(), 1);
        assert!(q(&c, "HD-003").is_empty());
        assert_eq!(q(&c, "anh scan")[0].matches[0].loc, "Tên file");
        // gần đúng tính trên cả cụm
        let f = q(&c, "hop dung");
        assert!(f.len() == 1 && f[0].fuzzy && f[0].score >= 80);
        assert!(q(&c, "thanhh toan")[0].fuzzy);
        let exact = Options { mode: "exact".into(), ..Options::default() };
        assert!(search(&c, "hop dung", &exact).unwrap().is_empty());
        assert_eq!(q(&c, "001 NOT bao").len(), 1);
        assert_eq!(q(&c, "bao OR phu").len(), 2);
        let pdf = Options { ext: ".pdf".into(), ..Options::default() };
        assert!(search(&c, "hop dong", &pdf).unwrap().is_empty());
        let big = Options { min_size: 1 << 20, ..Options::default() };
        assert!(search(&c, "hop dong", &big).unwrap().is_empty());
        assert!(preview(&c, h[0].id, h[0].matches[0].seg).unwrap().len() >= 3);
        assert_eq!(index(&mut c, &src, &mut |_, _| {}).unwrap().unchanged, 3);
        // đọc lại thất bại thì giữ nội dung cũ
        std::fs::write(src.join("a.txt"), [0xff, 0xff, 0xff]).unwrap();
        assert_eq!(index(&mut c, &src, &mut |_, _| {}).unwrap().errors, 1);
        assert_eq!(q(&c, "HD-001").len(), 1);
        let b = bulk(&c, "HD-001\nHD-999\n").unwrap();
        assert_eq!((b[0].found.len(), b[1].found.len()), (1, 0));
        assert!(csv(&bulk(&c, "=1+1").unwrap()).contains("\"'=1+1\""));
        assert!(indexed_path(&c, h[0].id).unwrap().ends_with("a.txt"));
        remember(&c, "hop dong").unwrap();
        assert_eq!(history(&c).unwrap(), ["hop dong"]);
        std::fs::remove_file(src.join("a.txt")).unwrap();
        assert_eq!(index(&mut c, &src, &mut |_, _| {}).unwrap().removed, 1);
        assert!(q(&c, "hop dong").is_empty());
        assert!(index(&mut c, &d.join("khong-co"), &mut |_, _| {}).is_err());
        // tìm giữa tên file và theo thư mục con
        std::fs::create_dir_all(src.join("Hop dong 2026")).unwrap();
        std::fs::write(src.join("Hop dong 2026/BienBanBanGiao.bin"), [0u8]).unwrap();
        index(&mut c, &src, &mut |_, _| {}).unwrap();
        assert_eq!(q(&c, "banbangiao")[0].matches[0].loc, "Tên file");
        assert_eq!(q(&c, "hop dong 2026")[0].matches[0].loc, "Thư mục");
        assert!(preview(&c, q(&c, "bangiao")[0].id, q(&c, "bangiao")[0].matches[0].seg).unwrap().len() == 1);
        std::fs::remove_dir_all(d).ok();
    }
    #[test]
    fn formats_settings_sources() {
        let d = std::env::temp_dir().join(format!("findall-test2-{}", std::process::id()));
        let src = d.join("src");
        std::fs::create_dir_all(src.join("phu")).unwrap();
        std::fs::create_dir_all(src.join("bo_qua")).unwrap();
        std::fs::write(src.join("mau.doc"), include_bytes!("../tests/mau.doc")).unwrap();
        let utf16: Vec<u8> = [0xff, 0xfe].into_iter().chain("Biên bản nghiệm thu".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        std::fs::write(src.join("phu/u.txt"), utf16).unwrap();
        std::fs::write(src.join("bo_qua/x.txt"), "bí mật").unwrap();
        let mut c = open(&d.join("i.db")).unwrap();
        index(&mut c, &src.join("phu"), &mut |_, _| {}).unwrap();
        save_settings(&c, &Settings { exclude: "bo_qua".into(), ..Settings::default() }).unwrap();
        assert_eq!(index(&mut c, &src, &mut |_, _| {}).unwrap().indexed, 1);
        assert_eq!(sources(&c).unwrap().len(), 1);
        assert!(index(&mut c, &src.join("phu"), &mut |_, _| {}).is_err());
        assert!(q(&c, "bi mat").is_empty());
        assert_eq!(q(&c, "nghiem thu").len(), 2);
        assert_eq!(q(&c, "thanh lý hợp đồng")[0].name, "mau.doc");
        let accent = Options { accent: true, ..Options::default() };
        assert_eq!(search(&c, "nghiệm thu", &accent).unwrap().len(), 2);
        assert!(search(&c, "nghiêm thu", &accent).unwrap().is_empty());
        let h = q(&c, "nghiem thu");
        let text = context(&c, &h).unwrap();
        assert!(text.contains("u.txt") && !text.contains(src.to_str().unwrap()));
        std::fs::remove_dir_all(d).ok();
    }
    /// Cần Tesseract trên máy: cargo test -- --ignored
    #[test]
    #[ignore]
    fn ocr_images_and_scanned_pdf() {
        let d = std::env::temp_dir().join(format!("findall-test3-{}", std::process::id()));
        let src = d.join("src");
        std::fs::create_dir_all(&src).unwrap();
        for f in std::fs::read_dir(std::env::var("OCR_SAMPLES").unwrap()).unwrap() {
            let f = f.unwrap();
            std::fs::copy(f.path(), src.join(f.file_name())).unwrap();
        }
        let mut c = open(&d.join("i.db")).unwrap();
        index(&mut c, &src, &mut |_, _| {}).unwrap();
        assert!(q(&c, "hop dong thue kho").is_empty());
        save_settings(&c, &Settings { ocr: true, ..Settings::default() }).unwrap();
        index(&mut c, &src, &mut |_, _| {}).unwrap();
        let found: Vec<String> = q(&c, "hợp đồng thuê kho").into_iter().map(|h| h.name).collect();
        assert_eq!(found.len(), std::fs::read_dir(&src).unwrap().count(), "{found:?}");
        std::fs::remove_dir_all(d).ok();
    }
}
