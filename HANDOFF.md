# FindAll: handoff, bản hợp nhất 0.7.0 (28/12/2026, đối chiếu đặc tả 1.5)

**Trạng thái: bản thử. Chưa chạy trên Windows, chưa sẵn sàng phát hành.**

Đây là mã nguồn chung duy nhất. Nền: bản 0.5.0 của kỹ sư data. Ghép thêm từ bản 0.6.0: OCR đóng sẵn, tìm theo tên/thư mục, chạy nền.

## Đã có
- Đọc: PDF, DOCX, DOC, XLSX, XLS, PPTX, TXT, CSV; OCR PNG, JPG, TIFF, BMP, WEBP và trang PDF không có chữ (Tesseract + PDFium đóng kèm).
- Tìm: không dấu, "Đúng dấu", Kết hợp/Chính xác/Gần giống, cụm từ, AND/OR/NOT, giữa tên file, tên thư mục, lọc loại/nguồn/ngày/cỡ, tìm hàng loạt, xuất CSV.
- Quét: ghi tên trước rồi đọc nội dung, giới hạn 15 phút mỗi file, bỏ qua thư mục, tự quét lại, file cloud chỉ lấy tên.
- Ứng dụng: xem trước, Sáng/Tối, lịch sử, nhật ký, khay hệ thống, Ctrl+Shift+Space, chạy khi mở máy, Gemini (xem trước nội dung rồi mới gửi).

## Đã kiểm chứng (Linux, dữ liệu tự tạo)
- Test lõi: 2 đạt, 1 bỏ qua (test OCR cần mẫu riêng).
- 10 truy vấn thử cho kết quả đúng như mong đợi.
- OCR 7 ảnh: 97% từ đúng.
- 20.000 file TXT: quét đầu 15,4 s (bản nền 11,2 s), tìm 46 ms, gần giống 145 ms.
- Giao diện: tìm khi gõ, xem trước, trang Cài đặt, mở khung Gemini (không gửi).
- Bộ cài Windows build chéo (debug, GNU), có kèm ocr/ và WebView2Loader.dll.

## Chưa kiểm chứng
- Cài và chạy trên Windows; build.bat; GitHub Actions; OCR trên Windows.
- Khay, phím tắt, cửa sổ tìm nhanh, khởi động cùng máy.
- Gemini thật, Credential Manager, OneDrive/Google Drive.
- Tài liệu thật; 100.000 tài liệu; nâng cấp chỉ mục từ bản 0.6.0 (nên xóa %LOCALAPPDATA%\vn.findall.desktop\index.db* trước khi thử).

## Còn thiếu
RTF; xem trang PDF/ảnh gốc và tô vùng chữ; tạm dừng/hủy quét; theo dõi thay đổi tức thời; sắp xếp kết quả; ghim truy vấn; xuất XLSX; tiếng Anh; trợ giúp, phản hồi, website; tự cập nhật, ký số; phát hiện trùng lặp; toàn văn giấy phép thành phần đi kèm.

## Việc tiếp theo
1. Cài trên Windows, sửa lỗi.
2. Thử 50–100 tài liệu thật.
3. Tạm dừng/hủy quét, sắp xếp kết quả.
