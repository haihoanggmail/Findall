use std::{fs, io::Read, path::Path};
pub type Seg = (String, String); // (vị trí, nội dung)
const MAX: u64 = 50 * 1024 * 1024;

fn xml_text(xml: &str) -> String {
    let (mut out, mut tag, mut in_tag) = (String::new(), String::new(), false);
    for c in xml.chars() {
        match c {
            '<' => { in_tag = true; tag.clear() }
            '>' => { in_tag = false; if matches!(tag.as_str(), "/w:p" | "/a:p" | "w:tab/" | "w:br/") { out.push('\n') } }
            _ if in_tag => tag.push(c),
            _ => out.push(c),
        }
    }
    out.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}
fn lines(prefix: &str, text: &str) -> Vec<Seg> {
    text.lines().filter(|l| !l.trim().is_empty()).enumerate()
        .map(|(i, l)| (format!("{prefix} {}", i + 1), l.to_string())).collect()
}
fn entry(z: &mut zip::ZipArchive<fs::File>, name: &str) -> Option<String> {
    let mut s = String::new();
    z.by_name(name).ok()?.take(MAX).read_to_string(&mut s).ok()?;
    Some(s)
}
/// Ngày ghi theo dd/mm/yyyy; số nguyên lớn kèm thêm dạng có dấu chấm để gõ kiểu nào cũng ra.
fn cell_text(v: &calamine::Data) -> String {
    use calamine::{Data, DataType};
    match v {
        Data::DateTime(d) if d.is_datetime() => match v.as_datetime() {
            Some(t) => t.format("%d/%m/%Y").to_string(),
            None => v.to_string(),
        },
        Data::Float(f) if f.fract() == 0.0 && f.abs() >= 1000.0 && f.abs() < 1e15 => with_dots(*f as i64),
        Data::Int(i) if i.unsigned_abs() >= 1000 => with_dots(*i),
        _ => v.to_string(),
    }
}
fn with_dots(n: i64) -> String {
    let d = n.unsigned_abs().to_string();
    let mut s = String::new();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i) % 3 == 0 { s.push('.') }
        s.push(c);
    }
    format!("{n} ({}{s})", if n < 0 { "-" } else { "" })
}
/// Chữ từ TXT/CSV: UTF-8 hoặc UTF-16 có BOM.
fn decode(b: Vec<u8>) -> Option<String> {
    let le = b.starts_with(&[0xff, 0xfe]);
    if le || b.starts_with(&[0xfe, 0xff]) {
        if b.len() % 2 != 0 { return None; }
        let units = b[2..].chunks_exact(2).map(|x| if le { u16::from_le_bytes([x[0], x[1]]) } else { u16::from_be_bytes([x[0], x[1]]) });
        return char::decode_utf16(units).collect::<Result<String, _>>().ok();
    }
    String::from_utf8(b).ok().map(|s| s.trim_start_matches('\u{feff}').to_string())
}
/// PDF: trang có chữ lấy chữ; trang không có chữ được dựng thành ảnh rồi OCR.
fn pdf(p: &Path, ocr: bool) -> Option<Vec<Seg>> {
    let pages = std::panic::catch_unwind(|| pdf_extract::extract_text_by_pages(p).unwrap_or_default()).unwrap_or_default();
    let has = |i: usize| pages.get(i).is_some_and(|t| t.trim().chars().count() >= 5);
    let mut out: Vec<(usize, Seg)> = pages.iter().enumerate().filter(|(_, t)| !t.trim().is_empty())
        .map(|(i, t)| (i, (format!("Trang {}", i + 1), t.clone()))).collect();
    if ocr {
        for (i, t) in crate::ocr::pdf(&fs::read(p).ok()?, has) {
            out.extend(lines(&format!("Trang {} (OCR) dòng", i + 1), &t).into_iter().map(|s| (i, s)));
        }
    }
    out.sort_by_key(|x| x.0);
    if out.is_empty() { None } else { Some(out.into_iter().map(|x| x.1).collect()) }
}
/// None = chỉ tìm được theo tên (chưa hỗ trợ, quá lớn hoặc lỗi đọc).
pub fn extract(p: &Path, ocr: bool) -> Option<Vec<Seg>> {
    if fs::metadata(p).ok()?.len() > MAX { return None; }
    let ext = p.extension()?.to_string_lossy().to_lowercase();
    match ext.as_str() {
        "txt" | "csv" => Some(lines("Dòng", &decode(fs::read(p).ok()?)?)),
        "doc" => Some(lines("Đoạn", &crate::doc::text(p)?)),
        "png" | "jpg" | "jpeg" | "bmp" | "tif" | "tiff" | "webp" if ocr => {
            let out = lines("OCR dòng", &crate::ocr::image(fs::read(p).ok()?)?);
            if out.is_empty() { None } else { Some(out) }
        }
        "docx" => {
            let mut z = zip::ZipArchive::new(fs::File::open(p).ok()?).ok()?;
            let mut out = lines("Đoạn", &xml_text(&entry(&mut z, "word/document.xml")?));
            let mut extra: Vec<(String, &str)> = vec![("word/footnotes.xml".into(), "Chú thích")];
            for i in 1..=9 {
                extra.push((format!("word/header{i}.xml"), "Đầu trang"));
                extra.push((format!("word/footer{i}.xml"), "Chân trang"));
            }
            for (name, label) in extra {
                if let Some(x) = entry(&mut z, &name) { out.extend(lines(label, &xml_text(&x))); }
            }
            Some(out)
        }
        "pptx" => {
            let mut z = zip::ZipArchive::new(fs::File::open(p).ok()?).ok()?;
            let mut out = vec![];
            // Số slide theo tên file trong gói, có thể khác thứ tự trình chiếu.
            for i in 1..=2000 {
                let Some(x) = entry(&mut z, &format!("ppt/slides/slide{i}.xml")) else { continue };
                out.push((format!("Slide {i}"), xml_text(&x)));
            }
            Some(out)
        }
        "xlsx" | "xls" => {
            use calamine::{open_workbook_auto, Reader};
            let mut wb = open_workbook_auto(p).ok()?;
            let mut out = vec![];
            for name in wb.sheet_names() {
                let r = wb.worksheet_range(&name).ok()?;
                let (r0, c0) = r.start().unwrap_or((0, 0));
                for (row, col, v) in r.used_cells() {
                    let (mut n, mut s) = (col as u32 + c0 + 1, String::new());
                    while n > 0 { s.insert(0, (b'A' + ((n - 1) % 26) as u8) as char); n = (n - 1) / 26; }
                    out.push((format!("{name}!{s}{}", row as u32 + r0 + 1), cell_text(v)));
                }
            }
            Some(out)
        }
        "pdf" => pdf(p, ocr),
        _ => None,
    }
}
