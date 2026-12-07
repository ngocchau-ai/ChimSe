# vivy-ecc-organ — Cơ quan ECC nội sinh của Vivy-OPC

## Bản dịch 5 dòng bình dị

1. Toàn bộ kho kỹ năng ECC (328 skill, 72 agent, 99 lệnh, 121 rule) được biên dịch thành **một file máy `ecc_organ.vecc` (~250 KB)**, không chứa văn xuôi.
2. File `.md` gốc **giữ nguyên** ở `vendor_raw/ecc/`. Mỗi slot máy trỏ tới đúng một file `.md` kèm băm nội dung, và chỉ đọc file đó khi được định tuyến trúng.
3. **Không còn MCP**: 40 mục phụ thuộc MCP bị cắt khỏi đường định tuyến mặc định, chỉ bật khi được cho phép rõ ràng.
4. Ba hook an toàn của ECC chạy **bằng Rust trong tiến trình** (không Node), khớp 100% hành vi bản gốc, nhanh hơn khoảng 16 lần khi gọi như tiến trình riêng.
5. Organ xuất sẵn slot DB#1 (`CompiledVSkillSlot` 72 B, `DirectToolSlot` 64 B) để Vivy-OPC nạp. **Chưa nối vào `src/` lõi**: bước nối là một bước nguyên tử riêng, chờ chủ sở hữu duyệt.

## Vị trí trong kiến trúc Vivy

```
Vivy Core / Core 1 ── quyết định pod + truy vấn
        │
NPS Core ── duyệt / chặn theo risk_tier R0..R3, chấm điểm sau thực thi
        │
Vivy_OPC (Rust-DSH)
  └─ organs/ecc_organ  ← crate này
       ├─ .vecc  (slot 64 B · trigger 16 B · bảng đường dẫn · footer FNV)
       ├─ Router (băm trigger → top-k slot, lọc theo TaskPod / rủi ro / MCP)
       ├─ hooks  (config-protection · doc-file-warning · git-push-reminder)
       └─ opc_bridge → ecc_vskills.opc72 / ecc_hooks.opc64 → DB#1 (VOPCDB01)
  └─ vendor_raw/ecc  ← file .md gốc của ECC (commit 4adeee6, v2.2.3), không sửa
```

* **TaskPod** dùng đúng 7 giá trị của `deferred_tools::TaskPodId`; **Division** dùng đúng 6 giá trị của `DivisionId`.
* Dải id riêng cho ECC trong DB#1: `vskill_id` và `tool_id` bắt đầu từ `0x4000`, không va chạm với vskill nội sinh.
* Ảnh `.vecc` ghi little-endian thủ công, **không `unsafe`**, nên giống hệt nhau giữa Windows và Linux và giữa các lần biên dịch.

## Định dạng `.vecc` (ngôn ngữ máy)

| Phần | Kích thước | Nội dung |
|---|---|---|
| Header | 64 B | `VECCSK01`, version, số slot/trigger, độ dài bảng chuỗi, `source_fnv`, số mục bị cắt MCP |
| Slot × N | 64 B | `slot_id, kind, task_pod, division, risk_tier, flags, name_fnv, md_path_fnv, md_content_fnv, md_bytes, path_off, path_len, trigger_count, trigger_first, code_tag[16]` |
| Trigger × M | 16 B | `token_fnv u64, slot_id u16, weight u16` (tên ×3, mô tả ×1) |
| Bảng chuỗi | thay đổi | chỉ là đường dẫn `.md` tương đối |
| Footer | 8 B | FNV-1a của toàn bộ byte phía trước. Sửa lén → từ chối nạp |

Chi tiết từng byte: chú thích đầu `src/vecc.rs` và `src/opc_bridge.rs`.

## Cách dùng

```powershell
cd organs\ecc_organ
cargo test ; cargo clippy --all-targets -- -D warnings
cargo build --release

# Biên dịch .md → file máy (đặt cạnh DB#1)
.\target\release\ecc-organ.exe compile vendor_raw\ecc memory\endogenous_db\ecc

# Thống kê, kiểm trôi lệch .md, định tuyến thử
.\target\release\ecc-organ.exe inspect memory\endogenous_db\ecc\ecc_organ.vecc
.\target\release\ecc-organ.exe verify  memory\endogenous_db\ecc\ecc_organ.vecc vendor_raw\ecc
.\target\release\ecc-organ.exe route   memory\endogenous_db\ecc\ecc_organ.vecc vendor_raw\ecc --k 3 write failing tests first tdd rust

# Hook theo giao thức stdin/stdout của ECC (exit 2 = chặn)
'{"tool_input":{"file_path":"src/TODO.md"}}' | .\target\release\ecc-organ.exe hook doc-file-warning
```

Tùy chọn `route`: `--pod 1..7` (lọc TaskPod), `--max-risk 0..3`, `--allow-mcp` (bật lại mục MCP), `--show` (in nội dung `.md` của kết quả đầu, sau khi đã kiểm băm).

Gọi trong Rust-DSH (khi đã duyệt bước nối):

```rust
let img = vivy_ecc_organ::vecc::VeccImage::read(path)?;
let router = vivy_ecc_organ::router::Router::new(&img);
let hits = router.route(query, &RouteOptions { pod: Some(TaskPod::SoftwareBackend), max_risk: 1, ..Default::default() });
let md = router.load_md(ecc_root, hits[0].slot_id)?; // fail-closed nếu .md bị sửa
let out = vivy_ecc_organ::hooks::HookId::ConfigProtection.run(&payload_json, false);
```

## Bằng chứng

| Hạng mục | Nhãn | Số đo |
|---|---|---|
| Biên dịch toàn bộ ECC v2.2.3 (commit `4adeee6`) | [ĐÃ ĐO] | 620 slot, 12.276 trigger, 254.173 byte, 233 ms; biên dịch 2 lần ra cùng byte |
| Tham chiếu `.md` | [ĐÃ ĐO] | `verify`: 620/620 khớp băm, 0 lỗi |
| Cắt MCP | [ĐÃ ĐO] | 40 mục bị cắt khỏi định tuyến mặc định; xuất DB#1 còn 580 vskill |
| Port hook bằng rust-anything | [ĐÃ ĐO] | `record` 123 ca từ JS gốc (phủ 42/42 dòng, 100%), `diff` 123/123, `gate` PASS |
| Đối chiếu đầu-cuối Node ↔ Rust | [ĐÃ ĐO] | 30/30 payload khớp byte-đối-byte (exit code, stdout, stderr), có file thật, symlink hỏng, MultiEdit |
| Tốc độ hook | [ĐÃ ĐO] | Node 37,5 ms/lần, Rust tiến trình riêng 2,3 ms/lần, trong tiến trình p95 2–3 µs (máy đo: container Linux, chưa đo trên máy trạm) |
| Định tuyến | [ĐÃ ĐO] | 2–19 µs/truy vấn trên 620 slot (container Linux) |
| Test & lint | [ĐÃ CÀI] | `cargo test` 27/27, `clippy -D warnings` 0 cảnh báo |
| Nối vào `src/lib.rs` / DB#1 | [ĐÃ CÀI] | `merge_ecc_organ` nạp 580 vskill + 3 hook lúc khởi động; layout byte khớp bộ ghi repr(C) của lõi (trừ 2 byte đệm) |
| Phân loại pod/division/rủi ro | [GIẢ THUYẾT] | Luật từ khóa tất định; chưa có bộ đề chấm độ đúng. Ước lượng ~75% đúng pod ở lần đầu |

Bộ ca gốc lưu ở `tests/fixtures/policy_cases.jsonl` (kèm `policy.original.js`) và được phát lại mỗi lần `cargo test`.

## Giới hạn đã biết

* Mới port 3/64 hook của ECC: ba hook thuần chính sách, an toàn, tất định. Các hook lớn (`block-no-verify` 1.516 dòng, `dev-command` + bộ tách shell, `gateguard`) là bước tiếp theo, đi cùng quy trình record → diff → gate.
* Trên Windows, organ chuẩn hóa `\` → `/` trước khi so luật config-protection, tương đương `path.win32.basename` của Node. Đối chiếu tự động mới chạy trên Linux.
* `doc-file-warning`: khi `file_path` là số thay vì chuỗi, bản JS ép kiểu sang chuỗi còn organ bỏ qua. Hook thật luôn nhận chuỗi.
* Rủi ro R3 đang gán bảo thủ (mô tả có "deploy/release/production…" → R3), để NPS Core chấm lại sau.
* Phân loại mới là luật từ khóa. NPS Core nên thay bằng điểm đo thực tế khi có biên nhận chạy tác vụ.

## Bước tiếp theo (mỗi bước một nguyên tử, chờ duyệt)

1. **[ĐÃ LÀM 30/11, chủ sở hữu duyệt] Nối organ vào lõi** (`src/ecc_organ_bridge.rs`, nạp ở `main.rs` Stage 2; 0 hồi quy: 124 pass, 15 fail có sẵn, clippy giữ 11 lỗi cũ): thêm `vivy-ecc-organ = { path = "organs/ecc_organ" }` vào `Cargo.toml`, nạp `ecc_vskills.opc72` vào `EndogenousSuperMemory.vskills` và `ecc_hooks.opc64` vào `direct_tools`. Impact Review: `code_impact` trên `lib.rs`, `arena.rs`, `dsh_distiller.rs`.
2. Gọi hook Rust ở cổng `PreToolUse` của `dsh_worker_pool`.
3. Port `block-no-verify` và `dev-command` bằng rust-anything (record → diff → gate).
4. Lập bộ đề định tuyến (≥100 truy vấn có nhãn) để đo độ đúng pod/slot. NPS Core chấm `utility_score_bp`.
