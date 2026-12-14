# ChimSe

> *Cánh chim nhỏ ngắm nhìn đại dương.*

[English](README.en.md) | **Tiếng Việt**

ChimSe là thân thể tự trị viết bằng Rust cho một agent: nhận việc, chạy việc trong git worktree cô lập, kiểm chứng cơ học từng bước và ghi lại quỹ đạo có biên nhận. ChimSe không tự làm não; suy luận do một engine model phục vụ.

## Ưu tiên model local

ChimSe được thiết kế để chạy với **model local** trên chính máy của bạn. Các nhà cung cấp API chỉ là đường dự phòng khi chưa có engine local, hoặc khi bạn chọn dùng API cho một việc cụ thể.

- **Tự nhận engine Cautreo.** Bộ định tuyến kiểm tra mức sẵn sàng của engine Cautreo trên máy: tệp chạy engine, shard trọng số backbone, tokenizer và manifest các expert. Khi đủ, việc chọn não `vivy` chạy trên engine local mà không cần cấu hình thêm.
- **Chuyển về local khi API đóng.** Khi mọi nhà cung cấp API trong danh sách đều không dùng được (hết hạn mức, thiếu khóa), việc được chuyển sang engine local nếu engine sẵn sàng, và nguồn chuyển được ghi nhãn rõ ràng. Nếu cả hai đều không có, việc được giữ lại chờ, không giả kết quả.
- **Chọn não theo từng việc.** Mỗi việc mang trường `brain` (`api` hoặc `vivy`). Chat mặc định dùng `api` cho tới khi bạn đổi `chat_brain` trong `config/brain_policy.json`.
- **Đường dense bị khóa.** Router từ chối cấu hình trỏ tới đường suy luận dense.

## Năng lực chính

- Hàng đợi việc bền trên SQLite (WAL + FTS5), khôi phục sau khi khởi động lại, lease và heartbeat cho worker.
- Worker chạy trong git worktree riêng; mỗi việc có hợp đồng với lệnh kiểm (`verify_cmd`), Audit Gate chỉ coi là xong khi lệnh kiểm đạt. Lệnh kiểm không thể hỏng (`exit 0`, `|| true`, ...) bị từ chối.
- Cổng bộ nhớ: não API không đọc được vùng bộ nhớ riêng (kể cả qua lệnh shell dùng glob, biến, tìm kiếm cả cây hay đọc lịch sử git) khi chưa được cấp quyền.
- Hạn mức phía client cho từng khóa API: theo phút, theo ngày và tổng token cả vòng đời (lưu bền, đóng an toàn khi tệp đếm hỏng).
- Số đo thật, không gán sẵn: điểm hồ sơ (FPY, TEI, TEA, EPS) chỉ hiện khi đủ mẫu từ kiểm chứng cơ học; thiếu mẫu thì ghi "chưa đo".
- Tự trị khi hàng đợi trống, theo nấc: rà lại việc vừa làm, thử đề xuất trên nhánh riêng có đo A/B, chưng cất bài học, soạn nhiệm vụ nháp. Không tự merge; giới hạn bởi công tắc, khoảng cách tối thiểu và số lần mỗi ngày.
- Nhiều agent trên cùng worker pool: mỗi agent có vai trò, não, công cụ và vùng nhớ riêng (`config/agents.json`); agent giao việc cho nhau qua nhánh git, agent kiểm tra không có quyền ghi và có thể trả việc về một lần. Không tự merge.
- Ứng dụng desktop (egui): Mục tiêu → Kế hoạch → Nhiệm vụ, nối tới daemon cục bộ.

## Cấu trúc thư mục

```text
src/              Thân thể Rust: hàng đợi, worker, vòng lặp công cụ, bộ nhớ, an toàn, định tuyến não
src/body_organs/  Giác quan OS / sandbox
organs/           Cơ quan nội sinh (ecc_organ, re_organ)
desktop/          Ứng dụng desktop (egui)
config/           Mẫu cấu hình (không chứa khóa)
docs/             Tài liệu kiến trúc
```

Phòng tập kiểm chứng (arena) chưa có trong bản phát hành này.

## Chạy và kiểm tra

```text
cargo build --release
cargo test --lib
cargo clippy --all-targets -- -D warnings
```

- Daemon HTTP mặc định nghe ở `127.0.0.1:3000`; các tuyến trạng thái và điều khiển đều yêu cầu xác thực (khóa quản trị sinh trong `config/admin_token.secret`).
- Sao chép `config/brain_policy.example.json` thành `config/brain_policy.json` để đặt thứ tự nhà cung cấp, hạn mức và chế độ tự trị.
- Khóa API đặt trong `config/api_vault.conf` (đã nằm trong `.gitignore`, không commit).
- Một số test cần dữ liệu cục bộ (ảnh bộ nhớ DB#1, kho nguồn trong `vendor_raw/`) không đi kèm repo; khi thiếu, các test đó sẽ báo không tìm thấy tệp. Trên máy sạch (13/12/2026): 271 test đạt, 22 đỏ; 21 trong số đó do thiếu DB#1 hoặc tệp bộ nhớ, 1 do thiếu một lệnh hệ thống trong sandbox (mã thoát 127).

## Chạy với model local qua Cautreo

ChimSe gọi engine qua API kiểu OpenAI, nên chạy được với `cautreo-server` của [Cautreo](https://github.com/ngocchau-ai/Cautreo) (bản Rust) trên cùng máy.

- **Prompt gọn cho model mạnh.** Bản tinh gọn 13/12/2026 rút prompt hệ thống và schema công cụ từ 7,4 KB xuống 3,4 KB; lượt gọi đầu từ 2655 xuống 1263 token.
- **Giữ prompt hệ thống y hệt từng byte giữa các lượt.** `cautreo-server` dùng chung bộ đệm tiền tố prompt cho mọi yêu cầu; chỉ phần đầu khớp chính xác mới được dùng lại. Đo trên Qwen4-35B-A3B 2-bit, RAM giới hạn 6 GB: 6 lượt chat chung một prompt hệ thống 1,35k token từ 464 s còn 97 s. Một dòng giờ hay bộ đếm trong prompt hệ thống sẽ làm hỏng điều này.
- **Giới hạn đã biết.** Qwen4-35B-A3B bản 1-bit (IQ1_S) quá yếu: không gọi được công cụ nào trong ChimSe. Bản 2-bit (IQ2_XXS) trả lời đúng bài tìm mã ẩn ở 32k token (khoảng 38 phút trên 4 vCPU), nhưng **chưa được thử** với vòng lặp công cụ của ChimSe.

## Giấy phép

Apache License 2.0. Xem [`LICENSE`](LICENSE) và [`NOTICE`](NOTICE).
