#![windows_subsystem = "windows"]
mod gemini;
use findall_core as core;
use std::{sync::{Arc, Mutex}, time::{Duration, Instant}};
use tauri::{menu::{Menu, MenuItem}, tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent}, Emitter, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
/// Đường dẫn database và khóa để mỗi lúc chỉ có một lượt quét.
#[derive(Clone)]
struct Db(std::path::PathBuf, Arc<Mutex<()>>);

fn scan(app: &tauri::AppHandle, db: &Db, path: &str) -> Result<core::Report, String> {
    let _one = db.1.lock().unwrap_or_else(|e| e.into_inner());
    let mut c = core::open(&db.0).map_err(|e| e.to_string())?;
    let r = core::index(&mut c, path.as_ref(), &mut |n, file| { let _ = app.emit("progress", (n, file)); });
    if let Err(x) = &r { let _ = core::log(&c, &format!("Lỗi quét {path}: {x}")); }
    r
}
fn show(app: &tauri::AppHandle, label: &str) {
    if let Some(w) = app.get_webview_window(label) { let _ = w.unminimize(); let _ = w.show(); let _ = w.set_focus(); }
}
#[tauri::command]
fn get_autostart(app: tauri::AppHandle) -> bool { app.autolaunch().is_enabled().unwrap_or(false) }
#[tauri::command]
fn set_autostart(app: tauri::AppHandle, on: bool) -> Result<(), String> {
    let a = app.autolaunch();
    if on == a.is_enabled().unwrap_or(false) { return Ok(()); }
    if on { a.enable() } else { a.disable() }.map_err(|e| e.to_string())
}

#[tauri::command]
async fn index_folder(app: tauri::AppHandle, db: tauri::State<'_, Db>, path: String) -> Result<core::Report, String> {
    let db = db.inner().clone();
    tauri::async_runtime::spawn_blocking(move || scan(&app, &db, &path)).await.map_err(|e| e.to_string())?
}
#[tauri::command]
async fn search(db: tauri::State<'_, Db>, query: String, options: core::Options, keep: Option<bool>) -> Result<Vec<core::FileHit>, String> {
    with(&db, move |c| { if keep != Some(false) { let _ = core::remember(c, &query); } core::search(c, &query, &options) }).await
}
#[tauri::command]
async fn open_file(db: tauri::State<'_, Db>, id: i64) -> Result<(), String> {
    let path = with(&db, move |c| core::indexed_path(c, id)).await?;
    // chỉ mở tài liệu và ảnh đã lập chỉ mục, không chạy file thực thi
    let ext = std::path::Path::new(&path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !["pdf", "doc", "docx", "rtf", "xls", "xlsx", "ppt", "pptx", "txt", "csv", "png", "jpg", "jpeg", "bmp", "tif", "tiff", "webp"].contains(&ext.as_str()) {
        return Err("Loại file này chỉ mở được thư mục chứa".into());
    }
    tauri_plugin_opener::open_path(path, None::<&str>).map_err(|e| e.to_string())
}
/// Chạy một thao tác database ngoài luồng giao diện.
async fn with<T: Send + 'static>(db: &Db, f: impl FnOnce(&core::Db) -> core::DbResult<T> + Send + 'static) -> Result<T, String> {
    let path = db.0.clone();
    tauri::async_runtime::spawn_blocking(move || core::open(&path).and_then(|c| f(&c)).map_err(|e| e.to_string()))
        .await.map_err(|e| e.to_string())?
}
#[tauri::command]
async fn history(db: tauri::State<'_, Db>) -> Result<Vec<String>, String> { with(&db, core::history).await }
#[tauri::command]
async fn clear_history(db: tauri::State<'_, Db>) -> Result<(), String> { with(&db, core::clear_history).await }
#[tauri::command]
async fn logs(db: tauri::State<'_, Db>) -> Result<Vec<String>, String> { with(&db, core::logs).await }
#[tauri::command]
async fn sources(db: tauri::State<'_, Db>) -> Result<Vec<String>, String> { with(&db, core::sources).await }
#[tauri::command]
async fn remove_source(db: tauri::State<'_, Db>, root: String) -> Result<(), String> { with(&db, move |c| core::remove_source(c, &root)).await }
#[tauri::command]
async fn unreadable(db: tauri::State<'_, Db>) -> Result<Vec<String>, String> { with(&db, core::unreadable).await }
#[tauri::command]
async fn preview(db: tauri::State<'_, Db>, id: i64, seg: i64) -> Result<Vec<(i64, String, String)>, String> { with(&db, move |c| core::preview(c, id, seg)).await }
#[tauri::command]
async fn bulk(db: tauri::State<'_, Db>, list: String) -> Result<Vec<core::Row>, String> { with(&db, move |c| core::bulk(c, &list)).await }
/// `target` do hộp thoại "Lưu" trả về.
#[tauri::command]
async fn export_bulk(db: tauri::State<'_, Db>, list: String, target: String) -> Result<(), String> {
    if !target.to_lowercase().ends_with(".csv") { return Err("Chỉ xuất ra file .csv".into()); }
    let text = with(&db, move |c| core::bulk(c, &list).map(|r| core::csv(&r))).await?;
    std::fs::write(target, text).map_err(|e| e.to_string())
}
#[tauri::command]
async fn export_results(db: tauri::State<'_, Db>, query: String, options: core::Options, target: String) -> Result<(), String> {
    if !target.to_lowercase().ends_with(".csv") { return Err("Chỉ xuất ra file .csv".into()); }
    let text = with(&db, move |c| core::search(c, &query, &options).map(|h| core::results_csv(&h))).await?;
    std::fs::write(target, text).map_err(|e| e.to_string())
}
#[tauri::command]
async fn get_settings(db: tauri::State<'_, Db>) -> Result<core::Settings, String> { with(&db, core::settings).await }
#[tauri::command]
async fn save_settings(db: tauri::State<'_, Db>, settings: core::Settings) -> Result<(), String> { with(&db, move |c| core::save_settings(c, &settings)).await }
#[tauri::command]
fn gemini_set_key(key: String) -> Result<(), String> { gemini::set_key(&key) }
#[tauri::command]
fn gemini_has_key() -> bool { gemini::key().is_some() }
/// Đoạn trích sẽ gửi, để người dùng xem trước.
#[tauri::command]
async fn gemini_context(db: tauri::State<'_, Db>, query: String, options: core::Options) -> Result<String, String> {
    with(&db, move |c| core::search(c, &query, &options).and_then(|h| core::context(c, &h))).await
}
/// Chỉ được gọi khi người dùng bấm Gửi; `context` là đúng nội dung đã hiện cho họ.
#[tauri::command]
async fn gemini_ask(db: tauri::State<'_, Db>, question: String, context: String) -> Result<String, String> {
    let cfg = with(&db, core::settings).await?;
    let key = gemini::key().ok_or("Chưa nhập Gemini API key trong Cài đặt")?;
    tauri::async_runtime::spawn_blocking(move || gemini::ask(None, &key, &cfg.model, &cfg.prompt, &question, &context))
        .await.map_err(|e| e.to_string())?
}
/// Chỉ mở thư mục chứa file, không chạy file.
#[tauri::command]
fn reveal(path: String) -> Result<(), String> {
    tauri_plugin_opener::reveal_item_in_dir(path).map_err(|e| e.to_string())
}
fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show(app, "main")))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--hidden"])))
        .plugin(tauri_plugin_global_shortcut::Builder::new()
            .with_handler(|app, _, e| if e.state() == ShortcutState::Pressed { show(app, "quick") }).build())
        .setup(|app| {
            let dir = app.path().app_local_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let db = Db(dir.join("index.db"), Default::default());
            let c = core::open(&db.0)?;
            core::ocr::init(app.path().resource_dir()?.join("ocr"));
            if !core::ocr::available() { core::log(&c, "Không thấy bộ OCR: chữ trong ảnh và PDF scan sẽ không tìm được")?; }
            core::refresh_for_ocr(&c)?;
            app.manage(db.clone());
            WebviewWindowBuilder::new(app, "quick", WebviewUrl::App("index.html".into()))
                .inner_size(640.0, 420.0).decorations(false).always_on_top(true).skip_taskbar(true).center().visible(false).build()?;
            if let Err(x) = app.global_shortcut().register("Ctrl+Shift+Space") { core::log(&c, &format!("Không đăng ký được phím tắt: {x}"))?; }
            let menu = Menu::with_items(app, &[
                &MenuItem::with_id(app, "quick", "Tìm nhanh", true, None::<&str>)?,
                &MenuItem::with_id(app, "main", "Mở FindAll", true, None::<&str>)?,
                &MenuItem::with_id(app, "quit", "Thoát", true, None::<&str>)?])?;
            let mut tray = TrayIconBuilder::new().menu(&menu).show_menu_on_left_click(false).tooltip("FindAll (Ctrl+Shift+Space)")
                .on_menu_event(|app, e| match e.id.as_ref() { "quit" => app.exit(0), id => show(app, id) })
                .on_tray_icon_event(|t, e| if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                    show(t.app_handle(), "quick")
                });
            if let Some(icon) = app.default_window_icon() { tray = tray.icon(icon.clone()); }
            tray.build(app)?;
            if !std::env::args().any(|a| a == "--hidden") { show(app.handle(), "main"); }
            // tự quét lại: lượt đầu sau 1 phút, sau đó theo chu kỳ trong Cài đặt
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let mut last: Option<Instant> = None;
                loop {
                    std::thread::sleep(Duration::from_secs(60));
                    let Ok(c) = core::open(&db.0) else { continue };
                    let minutes = core::settings(&c).map(|s| s.rescan_minutes as u64).unwrap_or(15);
                    if minutes == 0 || last.is_some_and(|t| t.elapsed() < Duration::from_secs(minutes * 60)) { continue; }
                    for root in core::sources(&c).unwrap_or_default() { let _ = scan(&handle, &db, &root); }
                    let _ = handle.emit("scanned", ());
                    last = Some(Instant::now());
                }
            });
            Ok(())
        })
        .on_window_event(|w, e| match e {
            WindowEvent::CloseRequested { api, .. } => {
                let keep = w.label() == "quick" || core::open(&w.state::<Db>().0).and_then(|c| core::settings(&c)).is_ok_and(|s| s.tray);
                if keep { api.prevent_close(); let _ = w.hide(); } else { w.app_handle().exit(0) }
            }
            WindowEvent::Focused(false) if w.label() == "quick" => { let _ = w.hide(); }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![index_folder, search, open_file, export_results, get_settings, save_settings, get_autostart, set_autostart, gemini_set_key, gemini_has_key, gemini_context, gemini_ask, reveal, sources, remove_source, unreadable, preview, bulk, export_bulk, history, clear_history, logs])
        .run(tauri::generate_context!())
        .expect("không khởi động được FindAll");
}
