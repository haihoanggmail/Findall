# FindAll 0.7.0: hướng dẫn triển khai

## Cách 1: build bộ cài trên GitHub (không cần cài công cụ)
1. Tạo repository private, đưa toàn bộ nội dung thư mục `findall` lên, gồm cả `.github`.
2. Mở tab Actions, chọn `windows`, bấm Run workflow (hoặc push là tự chạy).
3. Khi chạy xong, tải artifact `FindAll-setup`, giải nén và chạy file `.exe`.

Workflow này chưa được chạy thử. Nếu lỗi, gửi lại log.

## Cách 2: build trên máy Windows 10/11 64-bit
Cần: Node.js 22, Rust stable (MSVC), Visual Studio Build Tools (Desktop development with C++), WebView2.

    npm ci
    cargo test --manifest-path core/Cargo.toml
    npm run tauri dev      # chạy thử
    npm run tauri build    # bộ cài: src-tauri/target/release/bundle/nsis/

Hoặc bấm đúp `build.bat` ở thư mục gốc: kiểm tra Node và Rust, cài thư viện, chạy test, build rồi mở thư mục chứa bộ cài.

Build lần đầu cần Internet để tải thư viện.

## Sử dụng
Bấm "Thêm thư mục", chờ lập chỉ mục, gõ từ cần tìm rồi Enter. Cụm chính xác đặt trong dấu nháy kép.
Ứng dụng tự quét lại theo chu kỳ trong Cài đặt; muốn cập nhật ngay thì vào Nguồn dữ liệu, bấm "Cập nhật tất cả".

## Dữ liệu và gỡ lỗi
- Chỉ mục: `%LOCALAPPDATA%\vn.findall.desktop\index.db`. Đóng ứng dụng rồi xóa `index.db*` để lập lại từ đầu.
- Chỉ mục chứa nội dung tài liệu dạng không mã hóa.
- Bộ cài chưa ký số, Windows SmartScreen có thể cảnh báo.

## Đổi logo
Thay `logo.ico` ở thư mục gốc bằng file của bạn (nên có cỡ 256×256), rồi build lại. Nếu icon cũ còn hiện, xóa `src-tauri\target` trước khi build.

## Lưu ý bản 0.7.0
- OCR đã đóng sẵn, không cần cài Tesseract.
- Đưa mã lên GitHub bằng GitHub Desktop (có file lớn hơn 25 MB).
- Đang dùng bản cũ: thoát từ khay, xóa `%LOCALAPPDATA%\vn.findall.desktop\index.db*`, cài bản mới rồi thêm lại thư mục.
