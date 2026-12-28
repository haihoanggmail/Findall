use crate::words;
use unicode_normalization::UnicodeNormalization;
use rusqlite::{params, Connection, OptionalExtension, Result};
use std::collections::HashSet;

/// mode: "exact" | "fuzzy" | "hybrid".
#[derive(serde::Deserialize, Debug, Clone)]
#[serde(default)]
pub struct Options { pub mode: String, pub threshold: f64, pub ext: String, pub root: String, pub after: i64, pub min_size: i64, pub max_size: i64, pub accent: bool }
impl Default for Options {
    fn default() -> Self { Options { mode: "hybrid".into(), threshold: 0.8, ext: String::new(), root: String::new(), after: 0, min_size: 0, max_size: 0, accent: false } }
}
#[derive(serde::Serialize, Debug)]
pub struct Match { pub seg: i64, pub loc: String, pub snippet: Vec<(String, bool)> }
#[derive(serde::Serialize, Debug)]
pub struct FileHit { pub id: i64, pub name: String, pub path: String, pub size: i64, pub mtime: i64,
    pub fuzzy: bool, pub score: u8, pub terms: Vec<String>, pub matches: Vec<Match> }

const FILES: usize = 100;

/// Từ thường từ 3 chữ được khớp cả phần đầu (bao -> baocao); mã, số, cụm từ thì không.
fn prefixable(t: &str) -> bool { t.chars().count() >= 3 && !t.chars().any(|c| c.is_numeric() || c == ' ') }
fn term(t: &str) -> String { format!("\"{t}\"{}", if prefixable(t) { "*" } else { "" }) }
fn any(g: &[String]) -> String { format!("({})", g.iter().map(|t| term(t)).collect::<Vec<_>>().join(" OR ")) }

struct Query { must: Vec<Vec<String>>, not: Vec<String> }

/// Cú pháp: "cụm từ", OR, NOT (hoặc -từ). Mặc định là AND.
fn parse(input: &str) -> Query {
    let (mut must, mut not, mut or, mut neg): (Vec<Vec<String>>, Vec<String>, bool, bool) = (vec![], vec![], false, false);
    for (i, part) in input.split('"').enumerate() {
        let chunks: Vec<&str> = if i % 2 == 1 { vec![part] } else { part.split_whitespace().collect() };
        for chunk in chunks {
            if i % 2 == 0 {
                match chunk { "AND" => continue, "OR" => { or = true; continue } "NOT" => { neg = true; continue } _ => {} }
            }
            let minus = i % 2 == 0 && chunk.starts_with('-') && chunk.len() > 1;
            let w = words(chunk);
            if w.is_empty() { continue; }
            // trong ngoặc kép, hoặc mã/ngày/số tiền (HD-001, 15/03/2026): giữ thành một cụm
            let tokens = if i % 2 == 1 || chunk.chars().any(|c| c.is_numeric()) { vec![w.join(" ")] } else { w };
            for t in tokens {
                if neg || minus { not.push(t) }
                else if or && !must.is_empty() { must.last_mut().unwrap().push(t) }
                else { must.push(vec![t]) }
                or = false;
            }
            neg = false;
        }
    }
    Query { must, not }
}

/// Điều kiện lọc dùng chung; ?2..?6.
const FILTER: &str = "AND (?2='' OR instr(','||?2||',', ','||lower(substr(f.name, length(rtrim(f.name, replace(f.name,'.','')))))||',')>0)
    AND (?3='' OR f.root=?3) AND f.mtime>=?4 AND f.size>=?5 AND (?6=0 OR f.size<=?6)";

struct Row { id: i64, name: String, path: String, size: i64, mtime: i64 }

fn files(c: &Connection, fts: &str, o: &Options, limit: usize) -> Result<Vec<Row>> {
    let sql = format!("SELECT f.id,f.name,f.path,f.size,f.mtime FROM doc JOIN files f ON f.id=doc.rowid
        WHERE doc MATCH ?1 {FILTER} ORDER BY rank LIMIT {limit}");
    c.prepare_cached(&sql)?.query_map(params![fts, o.ext, o.root, o.after, o.min_size, o.max_size],
        |x| Ok(Row { id: x.get(0)?, name: x.get(1)?, path: x.get(2)?, size: x.get(3)?, mtime: x.get(4)? }))?.collect()
}
/// Khoảng rowid các đoạn của một file (được ghi liền nhau).
fn span(c: &Connection, id: i64) -> Result<(i64, i64)> {
    c.prepare_cached("SELECT coalesce(min(id),0), coalesce(max(id),0) FROM seg WHERE file_id=?1")?
        .query_row([id], |x| Ok((x.get(0)?, x.get(1)?)))
}
/// Đọc các đoạn của một file rồi so trong bộ nhớ; hỏi lại FTS cho từng file rất chậm với truy vấn phần đầu từ.
fn segments(c: &Connection, id: i64, terms: &[String], limit: usize) -> Result<Vec<(i64, String, String)>> {
    let (lo, hi) = span(c, id)?;
    let mut st = c.prepare_cached("SELECT s.id,s.loc,s.body,fts.n FROM fts JOIN seg s ON s.id=fts.rowid
        WHERE fts.rowid BETWEEN ?1 AND ?2 AND s.file_id=?3")?;
    let mut rows = st.query([lo, hi, id])?;
    let mut out = vec![];
    while let Some(x) = rows.next()? {
        let n: String = x.get(3)?;
        let padded = format!(" {n} ");
        let found = terms.iter().any(|t| if t.contains(' ') { padded.contains(&format!(" {t} ")) }
            else if prefixable(t) { padded.contains(&format!(" {t}")) }
            else { padded.contains(&format!(" {t} ")) });
        if found {
            out.push((x.get(0)?, x.get(1)?, x.get(2)?));
            if out.len() >= limit { break; }
        }
    }
    Ok(out)
}
fn snippet(body: &str, terms: &HashSet<String>) -> Vec<(String, bool)> {
    let toks: Vec<&str> = body.split_whitespace().collect();
    let hit = |t: &str| words(t).iter().any(|w| terms.contains(w) || terms.iter().any(|x| prefixable(x) && w.starts_with(x.as_str())));
    let start = toks.iter().position(|t| hit(t)).unwrap_or(0).saturating_sub(8);
    toks.iter().skip(start).take(24).map(|t| (t.to_string(), hit(t))).collect()
}
fn highlight(groups: &[Vec<String>]) -> HashSet<String> { groups.iter().flatten().flat_map(|t| words(t)).collect() }

fn exact(c: &Connection, q: &Query, o: &Options) -> Result<Vec<FileHit>> {
    let mut expr = q.must.iter().map(|g| any(g)).collect::<Vec<_>>().join(" AND ");
    if !q.not.is_empty() { expr = format!("({expr}) NOT ({})", q.not.iter().map(|t| format!("\"{t}\"")).collect::<Vec<_>>().join(" OR ")); }
    let flat: Vec<String> = q.must.iter().flatten().cloned().collect();
    let terms = highlight(&q.must);
    let shown: Vec<String> = terms.iter().cloned().collect();
    let mut out = vec![];
    for f in files(c, &expr, o, FILES)? {
        let mut m = segments(c, f.id, &flat, 20)?;
        // đoạn nội dung trước, tên file sau
        m.sort_by_key(|x| x.1 == "Tên file");
        let mut matches: Vec<Match> = m.into_iter().map(|(seg, loc, body)| Match { seg, loc, snippet: snippet(&body, &terms) }).collect();
        if matches.is_empty() { // cụm từ nằm vắt qua hai đoạn
            matches.push(Match { seg: span(c, f.id)?.0, loc: "Nhiều đoạn".into(), snippet: vec![] });
        }
        out.push(FileHit { id: f.id, name: f.name, path: f.path, size: f.size, mtime: f.mtime, fuzzy: false, score: 100, terms: shown.clone(), matches });
    }
    Ok(out)
}
fn distance_score(a: &str, b: &str) -> f64 { strsim::normalized_damerau_levenshtein(a, b) }

/// Gần đúng: lọc ứng viên theo từng từ (sai tối đa 2 chữ), rồi chấm điểm trên cả cụm.
fn fuzzy(c: &Connection, q: &Query, o: &Options, seen: &HashSet<i64>) -> Result<Vec<FileHit>> {
    // mã, ngày, số tiền (có chữ số) phải khớp đúng; chỉ đoán phần chữ
    let (strict, soft): (Vec<&Vec<String>>, Vec<&Vec<String>>) = q.must.iter().partition(|g| g.iter().any(|t| t.chars().any(|c| c.is_numeric())));
    let plain: Vec<String> = soft.iter().flat_map(|g| g.iter()).flat_map(|p| words(p)).collect();
    let total = plain.join(" ").chars().count();
    let budget = (((1.0 - o.threshold) * total as f64) + 1e-9).floor() as usize;
    if total < 4 || budget == 0 { return Ok(vec![]); }
    let edits: Vec<usize> = plain.iter().map(|w| if w.len() < 2 { 0 } else { budget.min(if w.len() >= 7 { 2 } else { 1 }) }).collect();
    let mut groups: Vec<Vec<String>> = plain.iter().map(|w| vec![w.clone()]).collect();
    let lo = plain.iter().zip(&edits).map(|(w, e)| w.len().saturating_sub(*e)).min().unwrap_or(0);
    let hi = plain.iter().zip(&edits).map(|(w, e)| w.len() + e).max().unwrap_or(0);
    // từ đã chuẩn hóa hầu hết là ASCII nên độ dài byte = số chữ; từ có chữ số bị loại ngay trong SQL
    let mut near = c.prepare_cached("SELECT term FROM terms WHERE length(term) BETWEEN ?1 AND ?2 AND term NOT GLOB '*[0-9]*'")?;
    let mut rows = near.query([lo as i64, hi as i64])?;
    while let Some(x) = rows.next()? {
        let v = x.get_ref(0)?.as_str()?;
        for (i, w) in plain.iter().enumerate() {
            if edits[i] > 0 && groups[i].len() < 60 && v != w && v.len().abs_diff(w.len()) <= edits[i] && strsim::damerau_levenshtein(w, v) <= edits[i] {
                groups[i].push(v.to_string());
            }
        }
    }
    let mut expr = groups.iter().map(|g| any(g)).chain(strict.iter().map(|g| any(g))).collect::<Vec<_>>().join(" AND ");
    if !q.not.is_empty() { expr = format!("({expr}) NOT ({})", q.not.iter().map(|t| format!("\"{t}\"")).collect::<Vec<_>>().join(" OR ")); }
    let flat: Vec<String> = groups.iter().flatten().cloned().collect();
    let terms = highlight(&groups);
    let mut out = vec![];
    let n = plain.len();
    for f in files(c, &expr, o, 300)? {
        if seen.contains(&f.id) { continue; }
        let (mut best, mut matches) = (0.0f64, vec![]);
        for (seg, loc, body) in segments(c, f.id, &flat, 40)? {
            let toks = words(&body);
            let mut top = 0.0f64;
            for size in n.saturating_sub(1).max(1)..=n + 1 {
                for win in toks.windows(size.min(toks.len().max(1))) {
                    top = top.max(distance_score(&plain.join(" "), &win.join(" ")));
                }
            }
            if top + 1e-9 >= o.threshold && matches.len() < 10 {
                best = best.max(top);
                matches.push(Match { seg, loc, snippet: snippet(&body, &terms) });
            }
        }
        if matches.is_empty() { continue; }
        out.push(FileHit { id: f.id, name: f.name, path: f.path, size: f.size, mtime: f.mtime, fuzzy: true,
            score: (best * 100.0).round() as u8, terms: terms.iter().cloned().collect(), matches });
        if out.len() >= FILES { break; }
    }
    out.sort_by(|a, b| b.score.cmp(&a.score));
    Ok(out)
}
/// Mọi từ nằm trong tên file (kể cả giữa chữ, viết liền), hoặc trong đường dẫn tính từ thư mục nguồn.
fn by_name(c: &Connection, q: &Query, o: &Options, out: &mut Vec<FileHit>) -> Result<()> {
    if out.len() >= FILES { return Ok(()); }
    let groups: Vec<Vec<String>> = q.must.iter().map(|g| g.iter().map(|t| t.replace(' ', "")).collect()).collect();
    let has = |s: &str| groups.iter().all(|g| g.iter().any(|t| s.contains(t.as_str())));
    let seen: HashSet<i64> = out.iter().map(|h| h.id).collect();
    let terms: Vec<String> = highlight(&q.must).into_iter().collect();
    let sql = format!("SELECT f.id,f.name,f.path,f.size,f.mtime,f.root FROM files f WHERE ?1='' {FILTER}");
    let mut st = c.prepare_cached(&sql)?;
    let mut rows = st.query(params!["", o.ext, o.root, o.after, o.min_size, o.max_size])?;
    let (mut names, mut folders) = (vec![], vec![]);
    while let Some(x) = rows.next()? {
        let id: i64 = x.get(0)?;
        if seen.contains(&id) { continue; }
        let (name, path, root): (String, String, String) = (x.get(1)?, x.get(2)?, x.get(5)?);
        let in_name = has(&words(&name).concat());
        if !in_name {
            let base = std::path::Path::new(&root).parent().unwrap_or(std::path::Path::new(""));
            let rel = std::path::Path::new(&path).strip_prefix(base).map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
            if !has(&words(&rel).concat()) { continue; }
        }
        let list = if in_name { &mut names } else { &mut folders };
        if list.len() < FILES {
            list.push(FileHit { id, name, path, size: x.get(3)?, mtime: x.get(4)?, fuzzy: false, score: 100, terms: terms.clone(),
                matches: vec![Match { seg: 0, loc: if in_name { "Tên file" } else { "Thư mục" }.into(), snippet: vec![] }] });
        }
    }
    for mut h in names.into_iter().chain(folders).take(FILES - out.len()) {
        h.matches[0].seg = span(c, h.id)?.0;
        out.push(h);
    }
    Ok(())
}
/// Chữ thường, dựng sẵn (NFC), giữ dấu.
fn lower(s: &str) -> String { s.nfc().flat_map(char::to_lowercase).collect() }
/// Các từ phải có đúng dấu như đã gõ.
fn accented(query: &str) -> Vec<String> {
    let (mut out, mut neg) = (vec![], false);
    for w in query.split_whitespace() {
        if w == "NOT" { neg = true; continue }
        if !neg && !w.starts_with('-') && w != "OR" && w != "AND" {
            out.extend(lower(w).split(|c: char| !c.is_alphanumeric()).filter(|x| !x.is_empty()).map(String::from));
        }
        neg = false;
    }
    out
}
pub fn search(c: &Connection, query: &str, o: &Options) -> Result<Vec<FileHit>> {
    let q = parse(query);
    if q.must.is_empty() { return Ok(vec![]); }
    let mut out = if o.mode == "fuzzy" && !o.accent { vec![] } else { exact(c, &q, o)? };
    if o.accent {
        // lọc lại theo dấu: mỗi từ phải xuất hiện đúng dấu ở ít nhất một đoạn khớp; không đoán gần giống
        let want = accented(query);
        let any_or = query.split_whitespace().any(|w| w == "OR");
        let mut kept = vec![];
        for mut h in out {
            let mut found = vec![false; want.len()];
            let mut matches = vec![];
            for (seg, loc, body) in segments(c, h.id, &q.must.concat(), 2000)? {
                let low = lower(&body);
                let tokens: Vec<&str> = low.split(|c: char| !c.is_alphanumeric()).filter(|x| !x.is_empty()).collect();
                let mut here = false;
                for (i, w) in want.iter().enumerate() {
                    if tokens.iter().any(|t| *t == w) { found[i] = true; here = true; }
                }
                if here && matches.len() < 20 {
                    let terms = highlight(&q.must);
                    matches.push(Match { seg, loc, snippet: snippet(&body, &terms) });
                }
            }
            let ok = if any_or { found.iter().any(|x| *x) } else { found.iter().all(|x| *x) };
            if ok && !matches.is_empty() { h.matches = matches; kept.push(h); }
        }
        return Ok(kept);
    }
    if o.mode != "fuzzy" && q.not.is_empty() { by_name(c, &q, o, &mut out)?; }
    // Kết hợp: chỉ thêm gần đúng khi khớp đúng cho ít kết quả.
    if o.mode == "fuzzy" || (o.mode == "hybrid" && out.len() < 20) {
        let seen = out.iter().map(|h| h.id).collect();
        out.extend(fuzzy(c, &q, o, &seen)?);
    }
    Ok(out)
}
/// Danh sách kết quả dạng CSV (có BOM để Excel đọc đúng tiếng Việt, chặn công thức).
pub fn results_csv(hits: &[FileHit]) -> String {
    let cell = |s: &str| {
        let guard = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { "'" } else { "" };
        format!("\"{guard}{}\"", s.replace('"', "\"\""))
    };
    let mut out = String::from("\u{feff}Tên file,Đường dẫn,Độ giống,Vị trí,Đoạn khớp\r\n");
    for h in hits {
        for m in &h.matches {
            let text = m.snippet.iter().map(|x| x.0.as_str()).collect::<Vec<_>>().join(" ");
            out += &format!("{},{},{}%,{},{}\r\n", cell(&h.name), cell(&h.path), h.score, cell(&m.loc), cell(&text));
        }
    }
    out
}
/// Đường dẫn của một file đã lập chỉ mục (dùng để mở file).
pub fn indexed_path(c: &Connection, id: i64) -> Result<String> {
    c.query_row("SELECT path FROM files WHERE id=?1", [id], |x| x.get(0))
}
/// Các đoạn quanh vị trí khớp.
pub fn preview(c: &Connection, id: i64, seg: i64) -> Result<Vec<(i64, String, String)>> {
    let first: Option<i64> = c.query_row("SELECT id FROM seg WHERE file_id=?1 AND id<=?2 ORDER BY id DESC LIMIT 1 OFFSET 60",
        [id, seg], |x| x.get(0)).optional()?;
    c.prepare("SELECT id,loc,body FROM seg WHERE file_id=?1 AND id>=?2 ORDER BY id LIMIT 300")?
        .query_map([id, first.unwrap_or(0)], |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?)))?.collect()
}
