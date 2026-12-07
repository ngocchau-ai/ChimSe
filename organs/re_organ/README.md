# vivy-re-organ — Cơ quan dịch ngược của Vivy-OPC

## Bản dịch 5 dòng bình dị

1. **Việc làm thêm:** Vivy có cơ quan dịch ngược đủ **332/332 công cụ** của craft-anything (khóa commit `96a37e1`): đọc khoảng 20 định dạng (ELF, PE, Mach-O, DEX, WASM, Java class, ...), disassembler x86/ARM/WASM, phục hồi hàm, call graph, giải mã pseudo-code, so sánh phiên bản, vòng dựng lại và kiểm.
2. **Mượn và làm thật:**
   - *Mượn:* lõi craft-anything (MIT/Apache-2.0), dùng nguyên crate, không chép tay.
   - *Làm thật cho Vivy:* cổng rủi ro R0–R3, danh mục dạng máy `.vrtool` và `.opc64`, biên nhận 64 byte, cài thật công cụ `organ_elf_pe_cfg_disasm` (trước đây chỉ có tên trong danh mục).
3. **RAM và tệp động tới:**
   - Organ chạy ở **tiến trình riêng** (`re-organ`), nên lõi OPC không phải biên dịch engine craft.
   - Organ chỉ đọc file đích. Ghi duy nhất vào `memory/endogenous_db/re/` (danh mục và sổ biên nhận).
4. **Giữ nguyên:**
   - MCP và cửa sổ GUI của craft không dùng tới.
   - Công cụ gọi model hoặc agent ngoài (`ai_model_*`, `assets_*`, `rebuild_start/stop`, `project_builder_set`) bị ép lên R3: mặc định bộ não là Vivy Core.
5. **Con số đo kiểm:**
   - 332/332 công cụ khớp danh mục gốc.
   - 196/196 lần chạy công cụ R0 trên 4 định dạng (ELF, PE, WASM, JAR) và 64/64 lần phân tích hàm có tham số thật cho kết quả **giống hệt** craft-anything-cli.
   - Organ: test 7/7, clippy 0 cảnh báo. OPC sau khi nối: 124 pass, 0 hồi quy.

## Vị trí trong kiến trúc

```
Vivy Core ── mở khóa organ_elf_pe_cfg_disasm (pod OpsFileSystem) ──┐
NPS Core ── cấp Approval {max_risk, consent, deep}                  │
Vivy_OPC agent_loop ── re_organ_bridge::run_elf_pe_cfg_disasm ──────┤  (tiến trình riêng, timeout 300 s)
                                                                    ▼
organs/re_organ/target/release/re-organ  ──  craft-anything engine (formats · disasm · analysis · evidence)
        │                                         │
        ├─ re_tools.vrtool / re_tools.opc64 ──→ DB#1 direct_tools (0x5000..)
        └─ re_receipts.bin (biên nhận 64 B, append-only)
```

## Bậc rủi ro (suy từ `Effects` của chính công cụ craft)

| Bậc | Điều kiện | Số công cụ | Mặc định |
|---|---|---:|---|
| R0 | chỉ đọc / ghi sổ bằng chứng | 177 | được chạy |
| R1 | sửa chú thích đích, ghi file workspace | 40 | cần `--max-risk 1` |
| R2 | khởi chạy tiến trình phân tích, có thể bỏ dữ liệu | 28 | cần `--max-risk 2` |
| R3 | chạy mã của đích, đụng thiết bị, ra mạng, gọi AI ngoài | 87 | cần `--max-risk 3 --consent` |

Gọi vượt bậc thì organ từ chối **trước khi engine chạy** (mã thoát 2) và vẫn ghi biên nhận `DeniedRisk`.

## Cài đặt trên máy trạm (Windows)

craft-anything cần **Rust ≥ 1.97**. Bản Windows chính thức của craft dùng toolchain msvc:

```powershell
rustup update stable-x86_64-pc-windows-msvc
cd organs\re_organ
cargo +stable-x86_64-pc-windows-msvc build --release      # lần đầu khoảng 15–30 phút
cargo +stable-x86_64-pc-windows-msvc test --release
.\target\release\re-organ.exe catalog memory\endogenous_db\re
.\target\release\re-organ.exe parity tests\fixtures\craft_cli_commands.json
```

Nếu build ra thư mục khác, đặt `VIVY_RE_ORGAN_BIN` trỏ tới `re-organ.exe` để Vivy_OPC tìm thấy.

## Cách dùng

```powershell
# Công cụ Vivy gọi (organ_elf_pe_cfg_disasm): triage → section → hàm → call graph → mã máy
re-organ cfg C:\path\app.exe --options '{"max_functions":200,"disassemble":3,"max_nodes":200}'

# Bất kỳ công cụ nào trong 332, qua cổng rủi ro
re-organ call native_function_pseudocode --target C:\path\app.exe --params '{"function":"0x401000"}'
re-organ call core_target_triage --target x.bin --clean-room   # không nhìn vào bên trong (clean room)
re-organ call web_pages_list --max-risk 3 --consent            # R3: chỉ khi NPS Core cho phép
```

## Bằng chứng

| Hạng mục | Nhãn | Số đo |
|---|---|---|
| Danh mục công cụ so với craft-anything-cli | [ĐÃ ĐO] | 332/332, thiếu 0, thừa 0 (`re-organ parity`) |
| Hành vi công cụ R0 cần đích, tham số rỗng | [ĐÃ ĐO] | 196/196 giống hệt (ELF `ls`, PE `w32.exe`, WASM 565 KB, JAR); 45 thành công, 151 cùng lỗi tham số |
| Phân tích hàm với địa chỉ thật | [ĐÃ ĐO] | 64/64 thành công và giống hệt (8 công cụ × 4 hàm × ELF và PE) |
| `organ_elf_pe_cfg_disasm` | [ĐÃ ĐO] | ELF và PE: 7/7 bước thành công; có call graph từ entry point và mã máy thật |
| Cổng rủi ro | [ĐÃ ĐO] | R3 không có quyền → mã 2, engine không chạy; có quyền → engine chạy |
| Test, lint | [ĐÃ CÀI] | test 7/7, `clippy -D warnings` 0 cảnh báo (Linux, Rust 1.97) |
| Build trên Windows | [CHƯA ĐO] | Chưa build trên máy trạm; craft-anything có phát hành bản Windows chính thức |

So sánh bỏ qua các trường biến động theo lần chạy (`id`, mốc thời gian). Danh sách gốc nằm ở `tests/fixtures/craft_cli_commands.json` (sinh lại bằng `craft-anything-cli commands --format json`).

## Giới hạn đã biết

- Một số công cụ cần engine ngoài: Ghidra (chế độ Deep), jadx, adb, Frida, Chromium. Organ phơi đủ các công cụ đó, nhưng chúng chỉ chạy khi máy có engine (`setup_*` để cài, bậc R2/R3).
- Lần build đầu nặng (wasmtime, image, oxc).
- Vòng dựng lại (`rebuild_*`) của craft được thiết kế cho coding agent ngoài. Trong Vivy, Vivy Core đóng vai builder, nhưng việc nối Vivy Core vào vòng này chưa làm.
