//! Word 97–2003 (.doc): lấy chữ theo "piece table" trong [MS-DOC].
use std::io::Read;

fn u16at(b: &[u8], i: usize) -> Option<u16> { Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?)) }
fn u32at(b: &[u8], i: usize) -> Option<u32> { Some(u32::from_le_bytes(b.get(i..i.checked_add(4)?)?.try_into().ok()?)) }

fn cp1252(b: u8) -> char {
    const HIGH: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ";
    if (0x80..0xA0).contains(&b) { HIGH.chars().nth((b - 0x80) as usize).unwrap_or(' ') } else { b as char }
}

pub fn text(p: &std::path::Path) -> Option<String> {
    let mut file = cfb::open(p).ok()?;
    let mut stream = |name: &str| -> Option<Vec<u8>> {
        let mut v = vec![];
        file.open_stream(name).ok()?.read_to_end(&mut v).ok()?;
        Some(v)
    };
    let main = stream("WordDocument")?;
    let flags = u16at(&main, 0x0A)?;
    if flags & 0x0100 != 0 { return None; } // có mật khẩu
    let table = stream(if flags & 0x0200 != 0 { "1Table" } else { "0Table" })?;
    let (start, len) = (u32at(&main, 0x01A2)? as usize, u32at(&main, 0x01A6)? as usize);
    let clx = table.get(start..start.checked_add(len)?)?;
    let mut i = 0;
    while *clx.get(i)? == 1 { i += 3 + u16at(clx, i + 1)? as usize; }
    if *clx.get(i)? != 2 { return None; }
    let plc = clx.get(i + 5..(i + 5).checked_add(u32at(clx, i + 1)? as usize)?)?;
    let n = plc.len().checked_sub(4)? / 12;
    let mut raw = String::new();
    for k in 0..n {
        let count = u32at(plc, 4 * (k + 1))?.checked_sub(u32at(plc, 4 * k)?)? as usize;
        let fc = u32at(plc, 4 * (n + 1) + 8 * k + 2)?;
        let at = (fc & 0x3FFF_FFFF) as usize;
        if fc & 0x4000_0000 != 0 {
            raw.extend(main.get(at / 2..(at / 2).checked_add(count)?)?.iter().map(|b| cp1252(*b)));
        } else {
            let bytes = main.get(at..at.checked_add(count.checked_mul(2)?)?)?;
            raw.extend(char::decode_utf16(bytes.chunks_exact(2).map(|x| u16::from_le_bytes([x[0], x[1]]))).map(|c| c.unwrap_or(' ')));
        }
        if raw.len() > 20_000_000 { break; }
    }
    // bỏ mã trường (mục lục, liên kết), giữ phần hiển thị
    let (mut out, mut code) = (String::new(), 0u32);
    for c in raw.chars() {
        match c {
            '\u{13}' => code += 1,
            '\u{14}' | '\u{15}' => code = code.saturating_sub(1),
            _ if code > 0 => {}
            '\r' | '\u{7}' | '\u{b}' | '\u{c}' => out.push('\n'),
            c if c.is_control() && c != '\t' => {}
            c => out.push(c),
        }
    }
    Some(out)
}
