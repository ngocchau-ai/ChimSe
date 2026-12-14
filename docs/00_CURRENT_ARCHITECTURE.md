# Vivy_OPC — Kiến trúc hiện hành

**Hiệu lực từ:** 2026-12-04 (mục 2 cập nhật 2026-12-05)
**Thay thế:** toàn bộ bộ tài liệu cũ `01`–`06` và `VIVY1_*` (lưu nguyên văn ở `docs/archive/`, chỉ để tra lịch sử, không còn là đặc tả).

---

## 1. Mục tiêu

Vivy_OPC là **thân thể** của Vivy: tay chân, giác quan và phòng tập.

- Nhận **task được giao** (desktop, HTTP, Telegram), chạy từng việc trong **git worktree cô lập**.
- **Kiểm chứng cơ học** từng bước (exit code, test, clippy, schema), không để model tự chấm bài.
- Sinh **quỹ đạo có biên nhận** phục vụ việc học của Vivy.

Vivy_OPC **không**:
- tự làm não (suy luận do engine model bên ngoài repo này phục vụ);
- gọi đường suy luận dense (bị khóa ở tầng bridge);
- công bố số đo chưa qua cổng kiểm chứng.

## 2. Nguồn suy luận (não)

Thân thể không gắn cứng với một não nào. Mọi lượt suy luận (chat, ticket, gateway, Telegram) hỏi **một** bộ định tuyến duy nhất, `src/brain_router.rs`:

| Tình huống | Não | Ghi chú |
|---|---|---|
| Task chủ sở hữu giao, chọn `api` | Gemini / Qwen / DeepSeek theo thứ tự chủ sở hữu đặt | Provider hết gói ngày thì sang provider kế; hết cả thì sang Vivy (ghi nhãn); Vivy chưa sẵn sàng thì ticket chờ. Kết quả **không** tính là điểm Vivy. |
| Task chủ sở hữu giao, chọn `vivy` | Não Vivy (MoE) | **Đang chờ** engine. Chưa sẵn sàng thì ticket chờ, không giả hoàn thành. |
| Task thiếu lựa chọn não | — | Không đoán: HTTP trả `400 need_brain_choice`, Telegram hỏi lại, ticket cũ chưa có lựa chọn thì giữ lại. |
| Không có task (tự trị) | Chỉ Vivy | Vivy chưa sẵn sàng thì tự trị tạm dừng, không dùng API. |
| — | Dense | **Khóa.** Router trả lỗi nếu cấu hình trỏ tới cổng dense. |

### 2.1. Chọn não theo task
- Mỗi ticket mang trường `brain` (`api` | `vivy`). Lối vào: `POST /api/v1/dsh/tickets` và `POST /api/v1/opc/assign` (trường `brain` bắt buộc), Telegram `/task api|vivy <việc>` và `/workflow api|vivy <việc>`, dashboard web và desktop (ô chọn não khi giao việc).
- Việc tạo từ hội thoại (agent tự giao việc, xác nhận qua chat Telegram) đi theo não chat chủ sở hữu đã chọn (`chat_brain`).
- Bộ điều phối định tuyến **từng ticket** theo trường `brain`; mỗi não được hỏi tối đa một lần mỗi lượt bơm.

### 2.2. Thứ tự provider và gói ngày
- Chính sách (không chứa khóa) lưu cạnh kho khóa: `brain_policy.json` gồm thứ tự provider, bật/tắt, `chat_brain`, cách xưng hô. Biến môi trường `VIVY_OPC_BRAIN_MODE` ghi đè lựa chọn não của mọi task.
- `GET /api/v1/brain/policy` trả trạng thái từng provider: `open`, `closed_today` (kèm giờ mở lại), `no_key`, `disabled`, và provider đang dùng. `POST` nhận thứ tự + bật/tắt đầy đủ, từ chối provider lạ hoặc lặp. `POST /api/v1/brain/quota/reopen` mở lại một provider trước giờ reset.
- `src/quota_tracker.rs` nhận diện lỗi hết gói theo họ provider (Gemini `RESOURCE_EXHAUSTED`, DashScope `Throttling.AllocationQuota`, DeepSeek `Insufficient Balance`) và đóng provider tới mốc reset hằng ngày (Gemini 08:00 UTC, Qwen/DeepSeek 16:00 UTC). Lượt chat chuyển ngay sang provider kế; ticket được trả về hàng đợi, không bị đánh dấu xong. Trạng thái giữ qua lần khởi động lại (`config/provider_quota_state.json`, không chứa khóa).
- Desktop (tab Cài đặt) và dashboard web (cửa sổ Tùy chọn API) cùng sửa chính sách này: đổi thứ tự, bật/tắt, xem trạng thái gói ngày, thử kết nối.

### 2.3. Quyền bộ nhớ
- Mỗi bản ghi bộ nhớ mới mang nguồn tạo `origin`: `vivy`, `api:<provider>` hoặc `human`, kèm task (bảng `dsh_memory_origin`). Bản ghi cũ chưa có nguồn tính là `vivy`. Bài học chưng cất kế thừa nguồn của quỹ đạo gốc.
- Vivy đọc toàn bộ. Não API chỉ đọc vùng chung `api:*` cộng phạm vi chủ sở hữu cấp (bảng `memory_grants`: theo task, theo chủ đề, hoặc toàn bộ; cấp/thu hồi qua `/api/v1/memory/grants`).
- Áp dụng khi nạp ký ức vào prompt, khi tìm FTS5/playbook, và ở công cụ đọc file: não API không mở được `memory/` khi chưa được cấp. `src/memory_gate.rs` giữ luật; lỗi khi tra quyền tính là "không cho" (fail closed).
- Lệnh shell trong worktree cũng qua cổng này: lệnh chạm `memory/` hoặc có thể chạm tới nó (`find .`, `*`, `$`) bị từ chối, kèm cách làm được (công cụ đọc theo thư mục, hoặc ghi rõ thư mục con).

### 2.4. Ghi nhận mỗi lượt
- Gateway OpenAI-compatible trả `vivy_agent_telemetry` mỗi lượt: `brain_source`, provider/model, token, nhãn điểm `score_label` (`api_run` | `vivy_moe`).
- Lượt chat lưu provider đã trả lời (kể cả sau khi xoay vì hết gói); khi router bỏ qua một nguồn, log `[brain_router]` ghi nguồn bị bỏ qua và lý do (`fallback_from`).
- Khóa API nằm trong `config/api_vault.conf` (không commit).

## 3. Thân thể hiện có

Cột "Trạng thái" chỉ ghi những gì có bằng chứng. "Có unit test" ≠ "đã chạy thật đầu-cuối".

| Năng lực | Module chính | Trạng thái |
|---|---|---|
| Tiếp nhận sự kiện `off` / `observe` / `auto`, chống trùng, gom lô | `gateway.rs`, `dsh_store.rs` | E2E: `observe`/`off` PASS. Gom lô chưa nối vào daemon. |
| Bể worker `N+1` (1 slot ưu tiên cho người), tự đẩy lệnh > 5 s xuống nền | `dsh_worker_pool.rs` | E2E PASS (lệnh nền, dừng ticket, khôi phục sau `kill -9`). |
| Worktree cô lập + biên nhận bước | `foundry_locks.rs` | E2E PASS. |
| Vòng lặp công cụ nhiều lượt (đọc / vá / chạy / kiểm) | `agent_loop.rs` | E2E PASS với API (Qwen4 Q4): 4 việc sửa code thật đều xong. |
| Gác phiên: đọc-trước-ghi, vá khớp duy nhất | `session_guard.rs` | Có unit test. |
| Kho công cụ ngủ đông (FTS5) | `deferred_tools.rs` | Có unit test. |
| Bộ nhớ bền SQLite WAL + FTS5, chưng cất bài học | `dsh_store.rs`, `dsh_distiller.rs` | E2E PASS: khôi phục sau restart, tìm FTS5; chưng cất đã sửa (Gate 2 kiểm trên bản gốc). |
| Tường lửa `PASSIVE_DATA`, cổng xác thực HTTP | `security.rs` | Cổng xác thực: E2E PASS. `PASSIVE_DATA`: unit test. |
| Giác quan OS / web không cần API | `body_organs/`, `web_organ.rs`, `setup_probe.rs` | Healthboard E2E PASS. Web: unit test (chặn loopback nên không kiểm ở đây). |
| Mục tiêu → Kế hoạch → Nhiệm vụ, giao cho agent | `opc_goals.rs`, `desktop/` | E2E PASS sau khi sửa lỗi giao song song tạo ticket trùng. |
| Telegram, swarm, radar, bộ biên dịch VMC, boardroom | các module cùng tên | VMC PASS; radar PARTIAL. Telegram, swarm, boardroom chưa kiểm được live. |
| Phòng tập kiểm chứng | `arenas/sandbox_truth/` | Không có trong repo. |

Số liệu gán cứng chưa đo được đăng ký và gắn nhãn tại `src/fabricated_stats.rs`. Không trích dẫn các số đó như kết quả.

## 4. Mục tiêu giữ lại

### 4.1. Kiến trúc chuyên gia

- **Chuyên gia** = đơn vị trong **map chuyên gia đo được** của model (không phải persona gán sẵn bằng prompt).
- **Phòng ban** = nhóm các chuyên gia đó theo miền.
- Map bắt đầu **tĩnh** (định nghĩa ban đầu), sau đó **động**: chỉ thay đổi theo hiệu quả đo thật, mọi thay đổi qua sổ kiểm toán có phiên bản.
- Luồng gọi: chuyên gia **giao tiếp** nhận và phân loại → chuyên gia **phân tích nhiệm vụ** → chuyên gia thực thi. Tài nguyên hạn chế thì chạy tuần tự; dư tài nguyên thì nhân bản lõi.
- **Maker ≠ Checker:** chuyên gia làm không bao giờ tự nghiệm thu; verifier chạy ở tiến trình riêng.
- Điểm chuyên gia chỉ tính từ kết quả kiểm chứng cơ học (tỷ lệ đạt lần đầu, độ chính xác gọi công cụ, phạt nhánh cụt, chi phí token).

### 4.2. Tự trị 5 nấc

Khi hàng đợi task được giao trống và ngân sách còn, thân thể trượt qua 5 nấc:

| Nấc | Việc |
|:-:|---|
| 1 | Hoàn thành chuỗi task được giao. |
| 2 | Rà soát và tối ưu cái vừa làm (độ trễ, số bước, lỗi lặp). |
| 3 | Mở nhánh thử nghiệm mới, so sánh A/B có số đo với bản hiện hành. |
| 4 | "Dreaming": chưng cất bài học từ quỹ đạo đã kiểm chứng vào bộ nhớ. |
| 5 | Dựng sẵn nhiệm vụ nháp trong worktree cô lập để chủ sở hữu duyệt. |

Ràng buộc bắt buộc:
- Dừng khi chạm trần token / chi phí (`BudgetAndQuotaGovernor`).
- Việc mới mặc định ở chế độ `observe`; chỉ lên `auto` khi đã được duyệt.
- Mọi thao tác rủi ro cao (cài đặt hệ thống, xóa dữ liệu thật, phát hành, chi tiền) dừng ở checkpoint chờ chủ sở hữu.
- Nấc 1–5 không bao giờ tự merge hay phát hành.

Đã có trong code (`src/idle_autonomy.rs`, gọi từ `maybe_open_idle_ticket_once`):
- Mỗi lần hàng đợi API trống, thân thể chạy nấc 4 và phần đo của nấc 3 trên một luồng nền, rồi mở tối đa một ticket model cho nấc thấp nhất còn việc: 2, rồi 3, rồi 5.
- Nấc 2: rà quỹ đạo mới nhất của việc được giao (7 ngày gần nhất, chưa rà) theo số đo thật: số vòng, token, lệnh chậm nhất, lệnh lỗi lặp, nhánh cụt. Kết quả là `proposals/review_<ticket>.md` với ít nhất 3 mục.
- Nấc 3: áp một đề xuất của nấc 2 trong worktree riêng, chỉ khi việc được rà đã vào workspace (mọi file worker đổi đều giống trong workspace); trước đó nhánh thử chỉ làm lại việc ấy nên thân thể chuyển sang nấc 5. Lệnh kiểm là `idle_autonomy.experiment_gate_cmd`, chưa đặt thì bỏ qua nấc 3. Khi ticket xong, thân thể chạy lệnh đo xen kẽ trên bản gốc và bản thử, mỗi bên 2 lần, ghi bảng `dsh_idle_ab` và `proposals/ab_result.md`. Không merge.
- Nấc 4: chưng cất quỹ đạo đã kiểm chứng thành playbook (`distill_pending_trajectories_batch`), không cần gọi API.
- Nấc 5: soạn nhiệm vụ nháp như trước; lệnh kiểm nay chạy được cả trên Linux (`grep`) lẫn Windows (`findstr`).
- Vẫn giữ công tắc, khoảng cách tối thiểu và số lần mỗi ngày (`enabled`, `min_interval_min`, `max_per_day`).

### 4.3. Lớp nhiều agent

Đã có trong code (`src/agent_team.rs`), là lớp mỏng trên worker pool, không thêm vòng lặp mới:
- **Hồ sơ agent** (`config/agents.json`; thiếu hoặc sai thì dùng đội mẫu coder → checker): `id`, vai trò (một đoạn, vào prompt), não (`api` hoặc `vivy`), danh sách công cụ (hợp đồng chặn công cụ ngoài danh sách), `next` (agent nhận việc tiếp), `checker`. Vùng nhớ riêng `memory/agents/<id>.md`: mỗi việc một dòng, 5 dòng mới nhất vào prompt lần sau; agent không đọc ghi chú của agent khác.
- **Agent không phải tiến trình.** Mỗi bước là một ticket thường, dùng chung endpoint model, Audit Gate, lease và cổng RAM. Agent đang chờ không tốn gì.
- **Giao việc bằng git:** maker xong thì worktree được commit trên nhánh của nó; worktree của agent sau tạo từ nhánh đó, prompt có báo cáo của agent trước.
- **Maker ≠ Checker:** checker không có công cụ ghi (đội có checker cầm công cụ ghi bị từ chối). Ticket của checker chỉ đạt khi Audit Gate chạy lại lệnh kiểm của việc trong worktree của checker, tức trên đúng commit của maker. Checker báo lỗi thì việc quay về maker kèm nhận xét, tối đa `max_returns` lần (mặc định 1); sau đó việc dừng chờ chủ sở hữu. Mỗi agent có `max_steps` riêng (checker mẫu: 8; diff của commit cần xét có sẵn trong prompt vì cổng bộ nhớ chặn `git diff <rev>`, nên checker chỉ chạy lệnh kiểm và thử một trường hợp Việc đòi). Lượt cuối của mọi worker có lời nhắc kết luận ngay. Checker hết bước hoặc hỏi lại thay vì kết luận thì coi là chưa có kết luận: Audit Gate không được cho qua, việc dừng (`no_verdict`), không trả về maker.
- Việc và từng bước lưu ở `dsh_agent_job` / `dsh_agent_step`; daemon đẩy việc sang bước sau mỗi 2 nhịp. `GET /api/v1/dsh/agents` xem đội và việc; `POST /api/v1/dsh/agents` với `title`, `task`, `verify_cmd` mở việc (qua cổng nhận việc như ticket thường); thêm `start_at`, `base_branch`, `report` để bắt đầu giữa chuỗi trên một nhánh có sẵn, ví dụ đưa nhánh người làm sẵn cho checker xét. Kết quả là nhánh của maker, không tự merge.

## 5. Đã loại bỏ khỏi mục tiêu

Các phần dưới đây từng có trong bộ tài liệu cũ và **không còn là mục tiêu**. Code liên quan (nếu có) sẽ được gỡ sau khi kiểm toán xác định phần nào thực sự không dùng, kèm đánh giá ảnh hưởng và test.

- Hiến chương công ty Ngày 0 và danh mục sản phẩm thương mại (B2B / SaaS) gắn cứng.
- Giao thức "Cognitive Bytecode DSL" qua API và header tự nhận thức 3 trục.
- Lò chưng cất hàng loạt 200+ persona / 1.900+ skill sang `.vskill`; bảng "< 80 Đại Chuyên Gia" gán định.
- Đấu trường A/B/C cho repo ngoài, quy trình hấp thụ repo hàng tuần.
- Đăng nhập passkey phần cứng (cổng xác thực HTTP hiện có vẫn giữ).
- Các mục tiêu benchmark và số liệu hiệu năng không có biên nhận.

## 6. Kiểm toán thân thể

Đã chạy 14/12/2026 bằng API ngoài (Qwen4 Q4 qua Cautreo) với nhiệm vụ thật: xem `docs/01_E2E_AUDIT_2026-12-14.md`. 14 PASS, 4 FAIL đã sửa, 3 PARTIAL; một số năng lực chưa kiểm được ở môi trường này (Telegram, não Vivy, web thật).

## 7. Cổng chất lượng

- `cargo test --all-targets` và `cargo clippy --all-targets -- -D warnings`.
- Mỗi kết luận "hoạt động" phải có bằng chứng tái lập được.

## 8. Bản tinh gọn (13/12/2026)

Giữ thiết kế, bỏ phần thừa để model mạnh tự xoay xở với ít luật hơn.

- Đợt 1: sửa 8 lỗi chặn model thông minh. Hết vòng hoặc kẹt thì báo Blocked kèm câu hỏi, không coi là xong; worker đọc theo worktree của mình; chat giữ 8 lượt gần nhất; lỗi tạm (503, 429, hết giờ) được thử lại; daemon mặc định chỉ nghe 127.0.0.1.
- Đợt 2: prompt hệ thống và schema công cụ từ 7,4 KB còn 3,4 KB; lượt gọi đầu từ 2655 còn 1263 token; bộ lọc câu trả lời bớt gắt.
- Đợt 3: bỏ hai module không ai gọi (`dream_skill_lifecycle`, `provenance_and_toolforge`, khoảng 1,5k dòng). `--daemon` phục vụ ngay sau khi nạp DB#1 và các cơ quan, không chạy bản demo tự kiểm trước.
- Trên Linux, RAM trống đọc từ `/proc/meminfo`; trước đó cổng RAM luôn báo đầy nên việc nền không chạy.

Test: 271 đạt, 22 đỏ (21 thiếu DB#1 hoặc tệp bộ nhớ, 1 thiếu lệnh hệ thống). So với `main` trước đợt này (261 đạt, 26 đỏ): không có test mới đỏ; 2 test đi cùng module đã bỏ, 2 test đỏ cũ nay đạt.

Đợt tự trị (nhánh `autonomy/ladder`): thêm nấc 2–4 và sửa lệnh kiểm nấc 5 (trước đó dùng `findstr`, nên trên Linux luôn trượt). Xem mục 4.2.
- Model chạy trên chính máy (địa chỉ loopback) được chờ ít nhất 900 s mỗi lượt; API ngoài giữ 120 s. Trước đó ChimSe ngắt sau 120 s rồi gửi lại, còn Cautreo vẫn tính tiếp yêu cầu cũ nên các lần gửi lại xếp hàng sau nó.
- Câu trả lời bị cắt ở giới hạn token mà không có lệnh gọi công cụ không còn được coi là xong: ChimSe báo model rằng lệnh gọi đã mất và cho chạy tiếp, tối đa 2 lần.

Chạy với Cautreo: xem README. Giữ prompt hệ thống ổn định từng byte để dùng bộ đệm tiền tố của `cautreo-server`. Chưa đo: vòng lặp công cụ của ChimSe trên Qwen4 2-bit.

