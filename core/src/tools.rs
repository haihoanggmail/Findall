use crate::words;
use rusqlite::{Connection, Result};
pub type Db = Connection;
pub type DbResult<T> = Result<T>;

#[derive(serde::Serialize, Debug)]
pub struct Row { pub term: String, pub found: Vec<(String, String)> }

fn column(c: &Connection, sql: &str) -> Result<Vec<String>> {
    c.prepare(sql)?.query_map([], |x| x.get(0))?.collect()
}
pub fn sources(c: &Connection) -> Result<Vec<String>> { column(c, "SELECT DISTINCT root FROM files ORDER BY root") }
pub fn unreadable(c: &Connection) -> Result<Vec<String>> { column(c, "SELECT path FROM files WHERE readable=0 ORDER BY path LIMIT 500") }
/// Chỉ xóa chỉ mục, không đụng file gốc.
pub fn remove_source(c: &Connection, root: &str) -> Result<()> {
    c.execute("DELETE FROM files WHERE root=?1", [root]).map(|_| ())
}
pub fn bulk(c: &Connection, list: &str) -> Result<Vec<Row>> {
    let mut q = c.prepare("SELECT f.path,s.loc FROM fts JOIN seg s ON s.id=fts.rowid JOIN files f ON f.id=s.file_id
        WHERE fts MATCH ?1 ORDER BY f.path,s.id LIMIT 50")?;
    list.lines().map(str::trim).filter(|l| !l.is_empty()).take(500).map(|term| {
        let phrase = words(term).join(" ");
        let found = if phrase.is_empty() { vec![] } else {
            q.query_map([format!("\"{phrase}\"")], |x| Ok((x.get(0)?, x.get(1)?)))?.collect::<Result<_>>()?
        };
        Ok(Row { term: term.to_string(), found })
    }).collect()
}
pub fn csv(rows: &[Row]) -> String {
    let cell = |s: &str| {
        let guard = if s.starts_with(['=', '+', '-', '@', '\t']) { "'" } else { "" };
        format!("\"{guard}{}\"", s.replace('"', "\"\""))
    };
    let mut out = String::from("\u{feff}Từ cần tìm,Kết quả,Đường dẫn,Vị trí\r\n");
    for r in rows {
        if r.found.is_empty() { out += &format!("{},Không thấy,,\r\n", cell(&r.term)); }
        for (p, l) in &r.found { out += &format!("{},Thấy,{},{}\r\n", cell(&r.term), cell(p), cell(l)); }
    }
    out
}
pub fn log(c: &Connection, msg: &str) -> Result<()> {
    c.execute("INSERT INTO log(at,msg) VALUES(datetime('now','localtime'),?1)", [msg])?;
    c.execute("DELETE FROM log WHERE id <= (SELECT max(id) FROM log) - 2000", []).map(|_| ())
}
pub fn logs(c: &Connection) -> Result<Vec<String>> { column(c, "SELECT at || '  ' || msg FROM log ORDER BY id DESC LIMIT 500") }
pub fn remember(c: &Connection, q: &str) -> Result<()> {
    if q.trim().is_empty() { return Ok(()); }
    c.execute("INSERT OR REPLACE INTO history(q,at) VALUES(?1,datetime('now'))", [q.trim()])?;
    c.execute("DELETE FROM history WHERE q NOT IN (SELECT q FROM history ORDER BY rowid DESC LIMIT 100)", []).map(|_| ())
}
pub fn history(c: &Connection) -> Result<Vec<String>> { column(c, "SELECT q FROM history ORDER BY rowid DESC") }
pub fn clear_history(c: &Connection) -> Result<()> { c.execute("DELETE FROM history", []).map(|_| ()) }
/// Đoạn trích gửi cho AI: chỉ tên file và nội dung khớp, không kèm đường dẫn.
pub fn context(c: &Connection, hits: &[crate::FileHit]) -> Result<String> {
    let mut out = String::new();
    for (i, h) in hits.iter().take(8).enumerate() {
        for m in h.matches.iter().take(3) {
            let body: String = c.query_row("SELECT body FROM seg WHERE id=?1", [m.seg], |x| x.get(0))?;
            let body: String = body.chars().take(600).collect();
            out += &format!("[Tài liệu {}: {} | {}]\n{}\n\n", i + 1, h.name, m.loc, body.trim());
        }
    }
    Ok(out)
}
