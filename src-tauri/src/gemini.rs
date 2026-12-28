//! Gemini bằng key của người dùng. Key nằm trong Windows Credential Manager, không vào DB hay nhật ký.
const BASE: &str = "https://generativelanguage.googleapis.com";

fn entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new("FindAll", "gemini").map_err(|e| format!("Không mở được kho khóa: {e}"))
}
pub fn set_key(key: &str) -> Result<(), String> {
    let e = entry()?;
    if key.trim().is_empty() { let _ = e.delete_credential(); return Ok(()); }
    e.set_password(key.trim()).map_err(|x| format!("Không lưu được key: {x}"))
}
pub fn key() -> Option<String> { entry().ok()?.get_password().ok() }

pub fn ask(base: Option<&str>, key: &str, model: &str, prompt: &str, question: &str, context: &str) -> Result<String, String> {
    if model.is_empty() || !model.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c)) { return Err("Tên model không hợp lệ".into()); }
    let body = serde_json::json!({
        "systemInstruction": { "parts": [{ "text": prompt }] },
        "contents": [{ "role": "user", "parts": [{ "text": format!("Câu hỏi: {question}\n\nĐoạn trích:\n{context}") }] }]
    });
    let url = format!("{}/v1beta/models/{model}:generateContent", base.unwrap_or(BASE));
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(90))).http_status_as_error(false).build().into();
    let mut res = agent.post(&url).header("x-goog-api-key", key).header("content-type", "application/json")
        .send(body.to_string()).map_err(|e| format!("Không kết nối được Gemini: {e}"))?;
    let status = res.status().as_u16();
    let text = res.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    if status != 200 {
        return Err(format!("Gemini báo lỗi {status}: {}", v["error"]["message"].as_str().unwrap_or("không rõ")));
    }
    let answer: String = v["candidates"][0]["content"]["parts"].as_array().into_iter().flatten()
        .filter_map(|p| p["text"].as_str()).collect();
    if answer.is_empty() { Err("Gemini không trả lời nội dung nào".into()) } else { Ok(answer) }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    fn serve(status: &str, body: &str) -> (String, std::thread::JoinHandle<String>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let reply = format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let (mut req, mut buf) = (vec![], [0u8; 4096]);
            loop {
                let n = s.read(&mut buf).unwrap();
                req.extend(&buf[..n]);
                if n == 0 || req.ends_with(b"}]}}") || req.ends_with(b"}]}") { break; }
            }
            s.write_all(reply.as_bytes()).unwrap();
            String::from_utf8_lossy(&req).to_string()
        });
        (base, t)
    }
    #[test]
    fn request_and_response() {
        let (base, t) = serve("200 OK", r#"{"candidates":[{"content":{"parts":[{"text":"Được"}]}}]}"#);
        assert_eq!(super::ask(Some(&base), "k-thu", "gemini-flash-latest", "luật", "hỏi gì", "đoạn").unwrap(), "Được");
        let req = t.join().unwrap();
        assert!(req.starts_with("POST /v1beta/models/gemini-flash-latest:generateContent"));
        assert!(req.contains("x-goog-api-key: k-thu") && req.contains("hỏi gì"));
        let (base, t) = serve("400 Bad Request", r#"{"error":{"message":"API key not valid"}}"#);
        let e = super::ask(Some(&base), "k-thu", "m", "p", "q", "c").unwrap_err();
        assert!(e.contains("400") && e.contains("API key not valid") && !e.contains("k-thu"));
        t.join().unwrap();
        assert!(super::ask(None, "k", "../x", "p", "q", "c").is_err());
    }
}
