# Đặc tả Kiến trúc: Vivy_OPC Always-On & Cô lập Ngữ cảnh Đa cấp

**Phiên bản:** 2.0 (thay thế v1.0 ngày 2026-12-05)
**Ngày lập:** 2026-12-06
**Mục tiêu:** Vivy_OPC tự vận hành 24/7. Các agent dùng chung model API và kho nhớ nhưng không đọc chéo ngữ cảnh của nhau. Hạn chế tối đa việc dừng chờ chủ sở hữu duyệt giữa chừng.

**Thay đổi so với v1.0:** v1.0 mô tả một runtime Python và schema SQL mới. Vivy_OPC là repo Rust và đã có phần lớn hạ tầng này dưới tên DSH. v2.0 ánh xạ từng thành phần vào code thật (mục 3), bỏ phần trùng lặp và chỉ giữ việc còn thiếu (mục 6).

---

## 1. Nguyên lý cốt lõi

1. **Tách compute khỏi state.** Model (local hay cloud) là hàm không trạng thái. Danh tính, quyền và trí nhớ của agent nằm ở khung ngữ cảnh dựng riêng cho mỗi lượt và ở bộ quyền đọc bộ nhớ.
2. **Tách Brain, Hands, Log.**
   - Brain: Vivy điều phối (`brain_router`, kênh chat, router `ThinRouter`).
   - Hands: mỗi ticket chạy trong một git worktree riêng (`wt_*`), hủy và dựng lại được.
   - Log: SQLite WAL của `dsh_store` (trigger, ticket, effect, outbox, quỹ đạo) cùng WAL journal của vòng agent.
3. **Ngủ khi rảnh.** Daemon (`spawn_daemon_dispatcher`) chỉ gọi model khi có effect `launch` đến hạn. Khi rảnh, nó chỉ kiểm tra hàng đợi và gửi heartbeat watchdog, không tốn token.
4. **Human-on-the-loop.** Chủ sở hữu làm việc với Vivy và nhận báo cáo cuối. Worker không hỏi thẳng chủ sở hữu (xem quyết định D1).

## 2. Quyết định thiết kế (chủ sở hữu chốt 2026-12-05)

| Mã | Quyết định |
|---|---|
| D1 | Worker gặp đề bài mơ hồ thì **hỏi Vivy trước**. Chỉ khi Vivy không tự trả lời được, hoặc câu hỏi chạm vùng Đỏ, mới chuyển lên chủ sở hữu. |
| D2 | ACL bộ nhớ **giữ mô hình `origin` + grant** hiện có, nhưng **đóng vùng `api:*` đọc chung**. Worker API chỉ đọc bản ghi của chính task mình cộng phần được cấp quyền. |
| D3 | Thao tác R2 (cài đặt, credential, sửa hệ thống) và R3 (publish, chi tiền, xóa dữ liệu thật, tác động bên ngoài) **luôn thuộc vùng Đỏ**. Vivy không được tự duyệt. |
| D4 | Toàn bộ runtime viết bằng **Rust**, dựng trên `dsh_store` sẵn có. Không dựng runtime Python song song. |

## 3. Ánh xạ thành phần → code hiện có

Trạng thái: **Có** · **Một phần** · **Cần làm**.

### 3.1. Cô lập ngữ cảnh

| Thành phần | Trạng thái | Code |
|---|---|---|
| Khung ngữ cảnh dựng mới mỗi lượt | Có | `dsh_worker_pool.rs`: mỗi ticket bắt đầu từ `[system, user]` mới; gợi ý bộ nhớ chỉ lấy theo `ticket.id` |
| ACL bộ nhớ | Có (bước 3) | `memory_gate.rs`: nhãn `origin` (`vivy` / `api:<provider>` / `human`) + `task_id` (bảng `dsh_memory_origin`), quyền cấp qua `memory_grants` (`task` / `topic` / `all`), lỗi thì từ chối. Vùng `api:*` đọc chung đã đóng (D2) |
| Lọc tool | Có (bước 2) | `agent_loop.rs::build_tools_schema_for_role` (theo vai) + `deferred_tools.rs::assemble_turn_tool_surface` (theo pod), giao với `allowed_tools` của contract |
| Cổng ghi ngược | Một phần | Worker chỉ ghi trong worktree của mình; tool đọc file chặn đường dẫn bộ nhớ với brain API; `dsh_distiller` chỉ đưa quỹ đạo đã kiểm chứng vào FTS5/DB#1. Cần làm: Vivy duyệt rồi mới đưa kết quả từ worktree về repo chính |

### 3.2. Giao việc, kiểm toán, tự sửa sai

| Thành phần | Trạng thái | Code |
|---|---|---|
| `TaskContract` | Có (bước 1, 2) | `task_contract.rs` + trường `DshTicket.contract`; worker tuân theo contract |
| Biên nhận thực thi | Có | `VerifiedStepReceipt` (kiểm `exit_code == 0`), `DshAssignmentReport`, bảng `dsh_trajectory_trace` |
| Audit Gate + `FailureSignal` | Có (bước 4) | `audit_gate.rs`: chạy `verify_cmd` trong worktree, lệnh Đỏ bị chặn, xuất `FailureSignal` |
| Chẩn đoán 4 gốc + `CorrectiveDelta` | Có (bước 6) | `self_correction.rs`. Giới hạn: gốc lỗi chưa tự đổi contract hay grant |
| Circuit breaker | Có (bước 6) | 3 nấc theo audit (`self_correction::decide`), cộng `MAX_TRANSIENT_PROVIDER_RETRIES = 3` cho lỗi mạng và `session_guard.rs` cho worktree không tiến triển |
| Ngân sách | Có | Token cap mỗi task (`BrainPolicy.token_cap_per_task`, `budget_before_call`), tối đa 32 vòng, `quota_tracker` theo key, cổng RAM |
| Phân vùng rủi ro | Có (bước 7) | `security.rs`: `RiskTier`, `AuthorityClass`, `decision_zone` (mục 4), tem R3 một chạm của chủ sở hữu |

### 3.3. Hạ tầng Always-On

| Thành phần v1.0 | Trạng thái | Tương đương trong code |
|---|---|---|
| `event_inbox` | Có | Bảng `dsh_trigger` (`dedup_key UNIQUE`) + hàng đợi `dsh_effect` (`kind`, `due_ms`, `attempts`, `generation`, backoff) |
| `inbox_locks` | Có (bước 11) | Lease theo token từng lượt chạy, heartbeat gia hạn (`spawn_lease_heartbeat`), thu hồi lease hết hạn khi đang chạy (`recover_expired_leases`) và khi khởi động |
| `timers` + scheduler | Có (bước 8) | `scheduler.rs` trên `dsh_effect.due_ms`, nhận job bằng CAS; HTTP `/api/v1/schedules` |
| `outbox` + dispatcher | Có (bước 9) | `outbox_dispatch.rs`: `urgency` `immediate` / `digest`, backoff, nhận bằng CAS; Telegram hoặc console |
| Cổng webhook | Cần làm | Hàm ghi vào `dsh_trigger` đã có (`ingest_trigger_and_route`), chưa có endpoint chung |

## 4. Ma trận vùng tự quyết

- **Xanh, tự chạy:** đọc tài liệu và code, phân tích, viết nháp, sửa và chạy test *trong worktree của ticket*.
- **Vàng, Vivy tự duyệt:** chỉ gồm thao tác R1 đảo ngược được trong workspace, ví dụ đưa kết quả đã qua Audit Gate từ worktree về repo, ghi bài học đã kiểm chứng vào bộ nhớ, trả lời câu hỏi của worker (D1).
- **Đỏ, dừng nhánh và báo khẩn:** mọi thao tác R2/R3 (D3), vượt ngân sách, chạm tường lửa, circuit breaker ngắt mạch.

## 5. `TaskContract`

Định nghĩa trong `src/task_contract.rs`. Các trường đã có ở nơi khác không lặp lại trong contract: `task_id` là `ticket.id`, vai worker là `AgentRoleMode`, phạm vi bộ nhớ là `MemoryReader` + `memory_grants`.

```json
{
  "objective": "Mục tiêu đơn nhất, đo lường được",
  "negative_scope": ["Không sửa file ngoài src/runtime/"],
  "allowed_tools": ["read_workspace_file", "patch_worktree_file", "exec_worktree_cmd"],
  "acceptance": [
    { "text": "Test inbox chạy qua", "verify_cmd": "cargo test inbox" }
  ],
  "budget": { "max_steps": 12, "max_tokens": 24000 }
}
```

Quy tắc kiểm tra (sai một chỗ là từ chối cả phiếu):
- `objective` không rỗng, tối đa 2.000 ký tự.
- Không có mục `negative_scope` rỗng.
- Có ít nhất 1 tiêu chí nghiệm thu; không có `text` hoặc `verify_cmd` rỗng.
- `allowed_tools` không rỗng, không trùng, đều là tool worker có thật (lấy từ schema tool, không viết cứng).
- `max_steps` từ 1 đến 32; `max_tokens` từ 1 đến trần token mỗi task của chủ sở hữu.

- Từ chối trường lạ: viết sai tên `negative_scope` sẽ bị báo lỗi, không bị bỏ qua.
- Ký tự vô hình (khoảng trắng, ký tự điều khiển, zero-width) không tính là nội dung.

Chỉ phiếu đã qua kiểm tra (`ValidatedContract`, tạo qua `validate_for_worker` với policy thật) mới được lưu lên ticket. Không đổi phiếu khi ticket đã đóng hoặc worker đang chạy. Phiếu đọc lại từ kho phải kiểm tra lại trước khi dùng.

## 6. Luồng tự sửa sai (đã làm, bước 6)

1. **Audit Gate** chạy các `verify_cmd` trong worktree, kiểm `negative_scope` trên diff và kiểm biên nhận. Nếu không đạt, xuất `FailureSignal` gồm bước lỗi, bằng chứng và ràng buộc vi phạm. Audit Gate không tự sửa nghiệp vụ.
2. **Vivy chẩn đoán 4 gốc lỗi:**
   - Hiểu sai đề → siết `objective` và `negative_scope`.
   - Thiếu ngữ cảnh → cấp grant theo đúng task.
   - Lệch năng lực → chia nhỏ ticket hoặc đổi vai.
   - Lỗi kỹ thuật cục bộ → giữ contract, chỉ rõ chỗ sai.
3. **`CorrectiveDelta`** (`failed_point`, `forbidden_approach`, `required_direction`) được nạp vào một khung ngữ cảnh mới, không nối tiếp hội thoại đã lỗi.
4. **Circuit breaker:**
   - Lần 1: gửi `CorrectiveDelta`.
   - Lần 2: bắt buộc đổi chiến lược.
   - Lần 3: ngắt mạch, ghi báo cáo ngoại lệ (3 hướng đã thử và điểm nghẽn) vào outbox với mức khẩn.

## 7. Báo cáo 3 lớp (đã làm, bước 10)

1. **Kết quả:** `Pass` / `Exception`, kèm liên kết tới sản phẩm.
2. **Dấu vết:** số lần thử lại, gốc lỗi đã chẩn đoán, tóm tắt kiểm chứng của Audit Gate.
3. **Phản hồi:** điểm hoặc ghi chú của chủ sở hữu. Vivy rút phản hồi thành bài học, đi cùng đường với `dsh_distilled_lesson` hiện có.

## 8. Checklist triển khai

Mỗi bước là một thay đổi nguyên tử, có test riêng, qua `cargo test --all-targets`, `cargo clippy --all-targets -- -D warnings` và review độc lập trước khi sang bước sau.

- [x] **1.** Kiểu `TaskContract` + kiểm tra hợp lệ + lưu trên ticket (`task_contract.rs`, `DshTicket.contract`, `set_ticket_contract`).
- [x] **2.** Nối contract vào worker: tool gửi model = tool của vai ∩ `allowed_tools`; `negative_scope` và tiêu chí nghiệm thu đưa vào system prompt; ngân sách = min(contract, policy). Ticket không có contract chạy như cũ.
- [x] **3.** Đóng vùng `api:*` trong `memory_gate::may_read` (D2) và cập nhật test S7.
- [x] **4.** Audit Gate: chạy `verify_cmd` trong worktree, xuất `FailureSignal`. `verify_cmd` chỉ được chạy qua bộ thực thi sandbox của worktree, không chạy shell trên máy chủ. Contract đọc từ ticket phải được kiểm tra lại trước khi dùng.
- [x] **5.** Worker `blocked` → câu hỏi gửi Vivy trước, chỉ chuyển lên chủ sở hữu khi cần (D1).
- [x] **6.** Chẩn đoán 4 gốc + `CorrectiveDelta` + circuit breaker 3 nấc.
- [x] **7.** Ma trận vùng (mục 4) nối với `security.rs`; R2/R3 luôn Đỏ.
- [x] **8.** Timer và lịch định kỳ dựa trên `dsh_effect.due_ms`.
- [x] **9.** Outbox có `urgency` (`immediate` / `digest`) và gom digest.
- [x] **10.** Báo cáo 3 lớp + phản hồi của chủ sở hữu → bài học.
- [x] **11.** Gia hạn lease ticket bằng heartbeat khi task chạy lâu.
- [x] **12.** Kiểm thử tích hợp:
  - Chống đọc chéo: 2 task khác nhau trên cùng model API.
  - Tự sửa sai: cố tình tạo lỗi, hệ thống tự hoàn thành không cần chủ sở hữu.
  - Phục hồi: giết worker giữa chừng, lease hết hạn thì worker mới nhận lại, không mất ticket.
