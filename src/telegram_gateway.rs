//! Remote Telegram Gateway & Fail-Closed `PASSIVE_DATA` Firewall (`M8`).
//!
//! Enables two-way remote monitoring and control for the owner:
//! - Reads `config/telegram_gateway.json` (auto-bootstrapping a safe template when absent)
//!   plus environment overrides `VIVY_TELEGRAM_BOT_TOKEN` / `TELEGRAM_BOT_TOKEN` and
//!   `VIVY_TELEGRAM_CHAT_ID` / `TELEGRAM_CHAT_ID`.
//! - Fail-Closed `PASSIVE_DATA` Firewall: ONLY `chat_id` values present in `allowed_chat_ids`
//!   receive `TelegramAuthVerdict::AuthorizedOwner`. Any unknown `chat_id` or empty whitelist is
//!   quarantined (`QuarantinedPassiveData`, `0` command execution).
//! - Persistent Outbox (`memory/telegram_outbox/tg_msg_*.json`): when a bot token is not yet
//!   configured, formatted reports are durably queued with `status: "READY_AWAITING_BOT_TOKEN"`
//!   so zero hourly reports are ever lost.

use crate::curl_secret::{curl_config_line, run_curl_with_stdin_config, CURL_STDIN_CONFIG_ARGS};
use crate::dsh_store::now_epoch_ms;
use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_TELEGRAM_CONFIG_PATH: &str = r"config/telegram_gateway.json";
pub const DEFAULT_TELEGRAM_OUTBOX_DIR: &str = r"memory/telegram_outbox";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramGatewayConfig {
    pub enabled: bool,
    pub bot_token: String,
    pub default_chat_id: Option<i64>,
    pub allowed_chat_ids: Vec<i64>,
    #[serde(default)]
    pub last_update_id: Option<i64>,
    #[serde(default)]
    pub pending_confirmation_prompt: Option<String>,
    pub outbox_dir: String,
    pub note: String,
}

impl Default for TelegramGatewayConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            bot_token: String::new(),
            default_chat_id: None,
            allowed_chat_ids: Vec::new(),
            last_update_id: None,
            pending_confirmation_prompt: None,
            outbox_dir: DEFAULT_TELEGRAM_OUTBOX_DIR.replace('\\', "/"),
            note: "Fill bot_token & allowed_chat_ids (or set TELEGRAM_BOT_TOKEN & TELEGRAM_CHAT_ID) to enable live Telegram delivery.".to_string(),
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TelegramAuthVerdict {
    AuthorizedOwner = 1,
    QuarantinedPassiveData = 0,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TelegramCommand {
    Status,
    Radar,
    Arena,
    Scoreboard,
    Workflow { prompt: String },
    Task { prompt: String },
    Reply { ticket_id: String, answer: String },
    Unknown { raw_text: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramDispatchReceipt {
    pub status: String,
    pub delivered_live: bool,
    pub chat_id: Option<i64>,
    pub outbox_file: Option<String>,
    pub detail: String,
}

/// Load `telegram_gateway.json` (creating a safe default template if missing) and overlay env vars.
pub fn load_or_init_telegram_config(config_path: &Path) -> Result<TelegramGatewayConfig, String> {
    let mut cfg = if config_path.is_file() {
        let raw = fs::read_to_string(config_path)
            .map_err(|e| format!("TG_CONFIG_READ_ERROR: {}", e))?;
        serde_json::from_str::<TelegramGatewayConfig>(&raw)
            .map_err(|e| format!("TG_CONFIG_PARSE_ERROR: {}", e))?
    } else {
        let default_cfg = TelegramGatewayConfig::default();
        if let Some(parent) = config_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("TG_CONFIG_MKDIR_ERROR: {}", e))?;
        }
        let body = serde_json::to_string_pretty(&default_cfg)
            .map_err(|e| format!("TG_CONFIG_SER_ERROR: {}", e))?;
        fs::write(config_path, body).map_err(|e| format!("TG_CONFIG_WRITE_ERROR: {}", e))?;
        default_cfg
    };

    if let Ok(tok) = env::var("VIVY_TELEGRAM_BOT_TOKEN")
        .or_else(|_| env::var("TELEGRAM_BOT_TOKEN"))
    {
        if !tok.trim().is_empty() {
            cfg.bot_token = tok.trim().to_string();
        }
    }
    if let Ok(cid_raw) = env::var("VIVY_TELEGRAM_CHAT_ID")
        .or_else(|_| env::var("TELEGRAM_CHAT_ID"))
    {
        if let Ok(cid) = cid_raw.trim().parse::<i64>() {
            cfg.default_chat_id = Some(cid);
            if !cfg.allowed_chat_ids.contains(&cid) {
                cfg.allowed_chat_ids.push(cid);
            }
        }
    }
    Ok(cfg)
}

/// Fail-Closed `PASSIVE_DATA` firewall for incoming Telegram messages.
/// Empty whitelist or unrecognized `chat_id` ALWAYS returns `QuarantinedPassiveData`.
pub fn authorize_telegram_sender(
    cfg: &TelegramGatewayConfig,
    chat_id: i64,
) -> TelegramAuthVerdict {
    if !cfg.enabled || cfg.allowed_chat_ids.is_empty() {
        return TelegramAuthVerdict::QuarantinedPassiveData;
    }
    if cfg.allowed_chat_ids.contains(&chat_id) {
        TelegramAuthVerdict::AuthorizedOwner
    } else {
        TelegramAuthVerdict::QuarantinedPassiveData
    }
}

/// Parse an authorized owner command (`/status`, `/radar`, `/arena`, `/task ...`, `/reply <id> <text>`).
/// Returns `None` (fail-closed) if sender is not `AuthorizedOwner`.
pub fn parse_authorized_telegram_command(
    cfg: &TelegramGatewayConfig,
    chat_id: i64,
    text: &str,
) -> (TelegramAuthVerdict, Option<TelegramCommand>) {
    let verdict = authorize_telegram_sender(cfg, chat_id);
    if verdict != TelegramAuthVerdict::AuthorizedOwner {
        return (verdict, None);
    }
    let trimmed = text.trim();
    let cmd = if trimmed.eq_ignore_ascii_case("/status") {
        TelegramCommand::Status
    } else if trimmed.eq_ignore_ascii_case("/radar") {
        TelegramCommand::Radar
    } else if trimmed.eq_ignore_ascii_case("/arena") {
        TelegramCommand::Arena
    } else if trimmed.eq_ignore_ascii_case("/scoreboard") {
        TelegramCommand::Scoreboard
    } else if let Some(rest) = trimmed
        .strip_prefix("/workflow ")
        .or_else(|| trimmed.strip_prefix("/WORKFLOW "))
    {
        TelegramCommand::Workflow {
            prompt: rest.trim().to_string(),
        }
    } else if let Some(rest) = trimmed
        .strip_prefix("/task ")
        .or_else(|| trimmed.strip_prefix("/TASK "))
    {
        TelegramCommand::Task {
            prompt: rest.trim().to_string(),
        }
    } else if let Some(rest) = trimmed
        .strip_prefix("/reply ")
        .or_else(|| trimmed.strip_prefix("/REPLY "))
    {
        let mut parts = rest.trim().splitn(2, char::is_whitespace);
        let ticket_id = parts.next().unwrap_or("").trim().to_string();
        let answer = parts.next().unwrap_or("").trim().to_string();
        if ticket_id.is_empty() || answer.is_empty() {
            TelegramCommand::Unknown {
                raw_text: trimmed.to_string(),
            }
        } else {
            TelegramCommand::Reply { ticket_id, answer }
        }
    } else {
        TelegramCommand::Unknown {
            raw_text: trimmed.to_string(),
        }
    };
    (verdict, Some(cmd))
}

/// Dispatch a formatted report live to Telegram Bot API when configured (`allow_live_network=true`),
/// or durably queue it in `memory/telegram_outbox/` (`status: "READY_AWAITING_BOT_TOKEN"`).
pub fn dispatch_or_queue_telegram_report(
    cfg: &TelegramGatewayConfig,
    report_kind: &str,
    markdown_text: &str,
    allow_live_network: bool,
) -> Result<TelegramDispatchReceipt, String> {
    let outbox_dir = PathBuf::from(&cfg.outbox_dir);
    fs::create_dir_all(&outbox_dir).map_err(|e| format!("TG_OUTBOX_MKDIR_ERROR: {}", e))?;

    let target_chat = cfg
        .default_chat_id
        .or_else(|| cfg.allowed_chat_ids.first().copied());
    let has_live_creds = cfg.enabled && !cfg.bot_token.trim().is_empty() && target_chat.is_some();

    if has_live_creds && allow_live_network {
        if let Some(chat_id) = target_chat {
            let url = format!("https://api.telegram.org/bot{}/sendMessage", cfg.bot_token.trim());
            let payload = serde_json::json!({
                "chat_id": chat_id,
                "text": markdown_text,
                "parse_mode": "Markdown"
            })
            .to_string();
            let out = run_curl_with_stdin_config(&telegram_post_curl_argv(&payload), &curl_config_line("url", &url));
            if let Ok(o) = out {
                if o.status.success() {
                    return Ok(TelegramDispatchReceipt {
                        status: "DELIVERED_LIVE".to_string(),
                        delivered_live: true,
                        chat_id: Some(chat_id),
                        outbox_file: None,
                        detail: String::from_utf8_lossy(&o.stdout).trim().chars().take(240).collect(),
                    });
                }
            }
        }
    }

    let ts = now_epoch_ms();
    let safe_kind: String = report_kind
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    let out_path = outbox_dir.join(format!("tg_msg_{}_{}.json", safe_kind, ts));
    let status = if has_live_creds {
        "QUEUED_OFFLINE_RETRY"
    } else {
        "READY_AWAITING_BOT_TOKEN"
    };
    let queued_payload = serde_json::json!({
        "timestamp_epoch_ms": ts,
        "status": status,
        "report_kind": report_kind,
        "chat_id": target_chat,
        "markdown_text": markdown_text
    });
    fs::write(
        &out_path,
        serde_json::to_string_pretty(&queued_payload).unwrap_or_default(),
    )
    .map_err(|e| format!("TG_OUTBOX_WRITE_ERROR: {}", e))?;

    Ok(TelegramDispatchReceipt {
        status: status.to_string(),
        delivered_live: false,
        chat_id: target_chat,
        outbox_file: Some(out_path.to_string_lossy().replace('\\', "/")),
        detail: "Queued durably in telegram_outbox awaiting Telegram Bot Token/Chat ID.".to_string(),
    })
}

/// Summary of one Telegram polling + command dispatch + outbox flush cycle.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramPollReport {
    pub updates_seen: usize,
    pub auto_paired_owner_chat_id: Option<i64>,
    pub commands_executed: usize,
    pub strangers_quarantined: usize,
    pub outbox_flushed: usize,
    pub last_update_id: Option<i64>,
    pub replies_generated: Vec<String>,
}

fn save_telegram_config(config_path: &Path, cfg: &TelegramGatewayConfig) -> Result<(), String> {
    if let Some(parent) = config_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("TG_CFG_MKDIR_ERR: {}", e))?;
    }
    let body =
        serde_json::to_string_pretty(cfg).map_err(|e| format!("TG_CFG_SER_ERR: {}", e))?;
    fs::write(config_path, body).map_err(|e| format!("TG_CFG_WRITE_ERR: {}", e))
}

fn send_telegram_reply_text(
    cfg: &TelegramGatewayConfig,
    chat_id: i64,
    text: &str,
    allow_live_network: bool,
) -> bool {
    if !allow_live_network || cfg.bot_token.trim().is_empty() {
        return false;
    }
    let url = format!(
        "https://api.telegram.org/bot{}/sendMessage",
        cfg.bot_token.trim()
    );
    let payload = serde_json::json!({
        "chat_id": chat_id,
        "text": text
    })
    .to_string();
    run_curl_with_stdin_config(&telegram_post_curl_argv(&payload), &curl_config_line("url", &url))
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Send plain text (no parse mode, so `*`, `_` and backticks cannot make Telegram refuse it)
/// to the owner chat and check the API answer. `Err` when not configured, when live network
/// is off, or when Telegram does not answer `"ok":true`. Text is cut to Telegram's limit.
pub fn send_plain_text_checked(
    cfg: &TelegramGatewayConfig,
    text: &str,
    allow_live_network: bool,
) -> Result<(), String> {
    let chat_id = cfg
        .default_chat_id
        .or_else(|| cfg.allowed_chat_ids.first().copied())
        .ok_or_else(|| "TELEGRAM_NOT_CONFIGURED: no chat id".to_string())?;
    if !cfg.enabled || cfg.bot_token.trim().is_empty() {
        return Err("TELEGRAM_NOT_CONFIGURED: no bot token".to_string());
    }
    if !allow_live_network {
        return Err("TELEGRAM_LIVE_NETWORK_OFF".to_string());
    }
    let body: String = text.chars().take(4_000).collect();
    let url = format!("https://api.telegram.org/bot{}/sendMessage", cfg.bot_token.trim());
    let payload = serde_json::json!({ "chat_id": chat_id, "text": body }).to_string();
    let out = run_curl_with_stdin_config(&telegram_post_curl_argv(&payload), &curl_config_line("url", &url))
        .map_err(|e| format!("TELEGRAM_CURL_ERROR: {e}"))?;
    let answer = String::from_utf8_lossy(&out.stdout);
    let ok = serde_json::from_str::<serde_json::Value>(&answer)
        .ok()
        .and_then(|v| v.get("ok").and_then(|o| o.as_bool()))
        .unwrap_or(false);
    if ok {
        Ok(())
    } else {
        // Never echo the URL (it holds the token).
        Err(format!("TELEGRAM_SEND_FAILED: {}", answer.chars().take(200).collect::<String>()))
    }
}

fn flush_telegram_outbox(
    cfg: &TelegramGatewayConfig,
    chat_id: i64,
    allow_live_network: bool,
) -> usize {
    let outbox_dir = PathBuf::from(&cfg.outbox_dir);
    if !outbox_dir.is_dir() {
        return 0;
    }
    let mut files: Vec<PathBuf> = fs::read_dir(&outbox_dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("tg_") && n.ends_with(".json"))
                    .unwrap_or(false)
        })
        .collect();
    files.sort();

    let mut flushed = 0usize;
    for path in files.into_iter().take(10) {
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        let Some(md) = val.get("markdown_text").and_then(|v| v.as_str()) else {
            continue;
        };
        if !allow_live_network || send_telegram_reply_text(cfg, chat_id, md, true) {
            flushed += 1;
            if allow_live_network {
                let _ = fs::remove_file(&path);
            }
        }
    }
    flushed
}

fn humanize_division_vietnamese(div: crate::DivisionId) -> &'static str {
    match div {
        crate::DivisionId::ExecutiveAndProductCore => "Ban Lãnh đạo và Chiến lược Sản phẩm",
        crate::DivisionId::CoreEngineeringAndSystems => "Chuyên gia Kiến trúc và Hệ thống",
        crate::DivisionId::DesignVisualAndVideoStudio => "Chuyên gia Thiết kế và Đa phương tiện",
        crate::DivisionId::TribunalQaAndCyberSecurity => "Chuyên gia Kiểm định Độc lập và An toàn",
        crate::DivisionId::DataQuantAndSmeOperations => "Chuyên gia Tài chính, Dữ liệu và Vận hành",
        crate::DivisionId::FoundryAndToolEvolution => "Chuyên gia Tối ưu Công cụ và Năng lực",
    }
}

fn humanize_ram_zone_vietnamese(zone: u8) -> &'static str {
    match zone {
        0 => "rất khỏe và thoáng bộ nhớ",
        1 => "hơi bận nên em tự giảm xuống một luồng tiết kiệm",
        _ => "đang cao nên em tạm hoãn việc nền để giữ máy mượt cho @OWNER@",
    }
}

fn is_owner_confirmation_message(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    let confirm_tokens = [
        "ok",
        "đồng ý",
        "dong y",
        "chốt",
        "chot",
        "triển khai",
        "trien khai",
        "tiến hành",
        "tien hanh",
        "làm đi",
        "lam di",
        "xác nhận",
        "xac nhan",
        "yes",
        "duyệt",
        "duyet",
    ];
    confirm_tokens.iter().any(|k| lower.contains(k))
}

fn is_owner_cancellation_message(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    let cancel_tokens = [
        "hủy",
        "huy",
        "thôi",
        "thoi",
        "không",
        "khong",
        "chưa cần",
        "chua can",
        "dừng",
        "dung",
        "cancel",
    ];
    cancel_tokens.iter().any(|k| lower.contains(k))
}

fn execute_authorized_telegram_command(
    cfg: &mut TelegramGatewayConfig,
    cmd: &TelegramCommand,
    workspace_root: &Path,
    allow_live_network: bool,
) -> String {
    let raw_reply = match cmd {
        TelegramCommand::Status => {
            let brain = crate::brain_router::vivy_status_report();
            let gov = crate::vivy1_swarm::capture_live_autonomous_health_governor();
            let ledger_path = workspace_root.join("memory/coder_mission_ledger.json");
            let (accepted, replays, dreaming) = fs::read_to_string(&ledger_path)
                .ok()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .map(|v| {
                    (
                        v["passes_accepted"].as_u64().unwrap_or(0),
                        v["replays_at_8bit"].as_u64().unwrap_or(0),
                        v["dreaming_cycles_triggered"].as_u64().unwrap_or(0),
                    )
                })
                .unwrap_or((0, 0, 0));
            let brain_state = if brain.ready {
                "đang trực sẵn sàng"
            } else {
                "đang cần kiểm tra lại tệp khởi động"
            };
            format!(
                "Chào @OWNER@, hiện tại em Vivy đang {} với đủ {} cụm tri thức nội sinh. Máy chủ đang ở trạng thái {} (dùng khoảng {} phần trăm bộ nhớ, còn trống hơn {} MB, có thể chạy song song tối đa {} luồng). Từ đầu hành trình tới giờ em đã hoàn thành đạt chuẩn {} lượt kiểm định, tự rà soát sâu {} lượt và đúc kết bài học {} lần ạ.",
                brain_state,
                brain.registered_q2_shards,
                humanize_ram_zone_vietnamese(gov.zone),
                gov.memory_load_percent,
                gov.available_ram_mb,
                gov.recommended_clone_cap,
                accepted,
                replays,
                dreaming
            )
        }
        TelegramCommand::Radar => {
            let rep = crate::proactive_radar::scan_workspace_proactive_radar(workspace_root);
            if rep.suggestions.is_empty() {
                "Hiện tại mọi chỉ số đều ổn định, em chưa phát hiện cảnh báo mới nào cần @OWNER@ lưu tâm ạ.".to_string()
            } else {
                let lines: Vec<String> = rep
                    .suggestions
                    .iter()
                    .take(4)
                    .enumerate()
                    .map(|(i, s)| {
                        format!(
                            "{}. Mức ưu tiên {}: {} — Gợi ý của em: {}",
                            i + 1,
                            s.priority.label(),
                            s.title,
                            s.recommended_action
                        )
                    })
                    .collect();
                format!(
                    "Em vừa rà soát nhanh toàn bộ hệ thống và có {} gợi ý chủ động gửi @OWNER@:\n{}",
                    rep.suggestions.len(),
                    lines.join("\n")
                )
            }
        }
        TelegramCommand::Arena => {
            let arena_path =
                workspace_root.join("memory/watchdog_reports/super_coder_arena_latest.json");
            if let Ok(raw) = fs::read_to_string(&arena_path) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                    let s = &v["summary"];
                    return crate::organs::sanitize_natural_language_reply(&format!(
                        "Kết quả kiểm tra năng lực lập trình gần nhất của em đạt {}/{} bài vượt chuẩn ({:.1} phần trăm), chạy song song tăng tốc {:.2} lần và đã ghi nhận {} bài cần rèn luyện thêm ạ.",
                        s["total_passed"].as_u64().unwrap_or(0),
                        s["total_tasks"].as_u64().unwrap_or(0),
                        s["pass_at_2_8bit_replay_pct"].as_f64().unwrap_or(0.0),
                        s["parallel_speedup_x"].as_f64().unwrap_or(1.0),
                        s["dreaming_triggered"].as_u64().unwrap_or(0),
                    ));
                }
            }
            "Hiện chưa có kết quả kiểm tra năng lực nào được lưu, @OWNER@ muốn em chạy một lượt kiểm tra mới không ạ?".to_string()
        }
        TelegramCommand::Scoreboard => {
            let db1_path = workspace_root.join("memory/endogenous_db/vivy_opc_db1.bin");
            let mem = crate::EndogenousSuperMemory::read_binary_db1(&db1_path)
                .unwrap_or_else(|_| crate::EndogenousSuperMemory::new());
            let gov = crate::vivy1_swarm::capture_live_autonomous_health_governor();
            let mut sorted: Vec<&crate::MasterProfileSlot> = mem.profiles.iter().collect();
            sorted.sort_by_key(|p| std::cmp::Reverse(crate::profile_rank_key(p)));
            let top_lines: Vec<String> = sorted
                .into_iter()
                .take(5)
                .enumerate()
                .map(|(i, p)| {
                    format!(
                        "Hạng {}: {} — điểm thực chiến {} (đạt ngay lần đầu {}).",
                        i + 1,
                        humanize_division_vietnamese(crate::DivisionId::from_u8(p.division_id)),
                        crate::fmt_bp(p.eps_bp),
                        crate::fmt_bp(p.fpy_bp)
                    )
                })
                .collect();
            format!(
                "Dạ đây là nhóm chuyên gia đang dẫn đầu bảng điểm thực chiến của em (bộ nhớ hiện {}):\n{}",
                humanize_ram_zone_vietnamese(gov.zone),
                if top_lines.is_empty() {
                    "Hiện bảng điểm đang được khởi tạo mới ạ.".to_string()
                } else {
                    top_lines.join("\n")
                }
            )
        }
        TelegramCommand::Workflow { prompt } => {
            if let Some(reply) = telegram_intake_gate(workspace_root, prompt) {
                return crate::organs::sanitize_natural_language_reply(&reply);
            }
            let (workflow_brain, prompt) = crate::brain_router::split_brain_prefix(prompt);
            let db1_path = workspace_root.join("memory/endogenous_db/vivy_opc_db1.bin");
            let mem = crate::EndogenousSuperMemory::read_binary_db1(&db1_path)
                .unwrap_or_else(|_| crate::EndogenousSuperMemory::new());
            let charter =
                crate::perpetual_vps::CompanyGenesisCharter::default_91s_ecosystem_charter();
            let plan = crate::boardroom_workflow::CeoCtoCfoOrchestrator::plan_workflow(
                &mem, &charter, prompt, 60_000, None,
            );
            if plan.ceo.kind == crate::boardroom_workflow::CeoIntakeKind::BlockedAntiGoal {
                "Dạ em xin phép dừng đề xuất này vì nội dung đi ngược với nguyên tắc cốt lõi mà @OWNER@ đã đặt ra ạ.".to_string()
            } else {
                let mut brain_note = String::new();
                if plan.ceo.kind == crate::boardroom_workflow::CeoIntakeKind::MissionWorkflow {
                    match workflow_brain {
                        Some(brain) => {
                            let db_path = workspace_root.join("memory/dsh_state.sqlite3");
                            let pool = crate::dsh_worker_pool::DshAsyncWorkerPool::new(
                                2,
                                &db_path,
                                workspace_root,
                            );
                            let title: String = prompt.chars().take(60).collect();
                            let _ = pool.enqueue_background_ticket(
                                &title,
                                prompt,
                                "boardroom_workflow",
                                "owner",
                                brain,
                            );
                        }
                        None => {
                            brain_note = format!(
                                "\nEm chưa giao việc vì chưa có lựa chọn não. {} Ví dụ: /workflow vivy {}",
                                crate::brain_router::ask_brain_choice_message(),
                                prompt
                            );
                        }
                    }
                }
                let step_lines: Vec<String> = plan
                    .steps
                    .iter()
                    .map(|s| {
                        format!(
                            "Bước {}: {} (chuyên gia dẫn đầu có điểm thực chiến {}, có phương án dự phòng sẵn sàng).",
                            s.slot.step_order,
                            humanize_division_vietnamese(crate::DivisionId::from_u8(s.slot.division_id)),
                            crate::fmt_bp(s.slot.primary_eps_bp)
                        )
                    })
                    .collect();
                format!(
                    "Dạ em đã tiếp nhận nhiệm vụ của @OWNER@ và sắp xếp đội hình làm việc tuần tự theo bảng điểm thực chiến rồi ạ:\n{}\nTình trạng bộ nhớ hiện {} nên em sẽ xử lý gọn gàng từng bước và báo ngay khi có kết quả nhé @OWNER@.{}",
                    step_lines.join("\n"),
                    humanize_ram_zone_vietnamese(plan.cfo_governor.zone),
                    brain_note
                )
            }
        }
        TelegramCommand::Task { prompt } => {
            // D3: `/task api <việc>` or `/task vivy <việc>`; without a choice, ask instead of guessing.
            let (brain, prompt) = crate::brain_router::split_brain_prefix(prompt);
            let Some(brain) = brain.filter(|_| !prompt.is_empty()) else {
                return crate::organs::sanitize_natural_language_reply(&format!(
                    "{} Ví dụ: /task api sửa lỗi build, hoặc /task vivy sửa lỗi build.",
                    crate::brain_router::ask_brain_choice_message()
                ));
            };
            if let Some(reply) = telegram_intake_gate(workspace_root, prompt) {
                return crate::organs::sanitize_natural_language_reply(&reply);
            }
            let db_path = workspace_root.join("memory/dsh_state.sqlite3");
            let pool = crate::dsh_worker_pool::DshAsyncWorkerPool::new(2, &db_path, workspace_root);
            let title: String = prompt.chars().take(60).collect();
            match pool.enqueue_background_ticket(
                &title,
                prompt,
                "telegram_remote_task",
                "owner",
                brain,
            ) {
                Ok(tkt) => format!(
                    "Dạ em đã nhận việc \"{}\" và đưa vào hàng đợi xử lý rồi ạ. Em sẽ làm cẩn thận và báo ngay cho @OWNER@ khi xong nhé!",
                    tkt.title
                ),
                Err(_) => "Dạ hiện hàng đợi việc đang bận một chút, @OWNER@ nhắn lại giúp em sau ít giây nhé ạ.".to_string(),
            }
        }
        TelegramCommand::Reply { ticket_id, answer } => {
            let db_path = workspace_root.join("memory/dsh_state.sqlite3");
            let pool = crate::dsh_worker_pool::DshAsyncWorkerPool::new(2, &db_path, workspace_root);
            match pool.reply_ticket(ticket_id, answer, "owner") {
                Ok(_) => "Dạ em đã nhận được quyết định của @OWNER@ và đánh thức phần việc đang tạm chờ để tiếp tục ngay rồi ạ!".to_string(),
                Err(_) => "Dạ em chưa tìm thấy phần việc đang chờ tương ứng, @OWNER@ cho em thêm chút ngữ cảnh để em kiểm tra lại nhé ạ.".to_string(),
            }
        }
        TelegramCommand::Unknown { raw_text } => {
            // 1. Check if the Owner is confirming or cancelling a previously proposed mission
            if let Some(pending_task) = cfg.pending_confirmation_prompt.clone() {
                if is_owner_cancellation_message(raw_text) {
                    cfg.pending_confirmation_prompt = None;
                    return crate::organs::sanitize_natural_language_reply(
                        "Dạ vâng @OWNER@, em đã dừng đề xuất đó rồi ạ. Khi nào anh muốn bàn tiếp hoặc đổi hướng cứ nhắn em nhé!",
                    );
                }
                if is_owner_confirmation_message(raw_text) {
                    cfg.pending_confirmation_prompt = None;
                    if let Some(reply) = telegram_intake_gate(workspace_root, &pending_task) {
                        return crate::organs::sanitize_natural_language_reply(&reply);
                    }
                    let db1_path = workspace_root.join("memory/endogenous_db/vivy_opc_db1.bin");
                    let mem = crate::EndogenousSuperMemory::read_binary_db1(&db1_path)
                        .unwrap_or_else(|_| crate::EndogenousSuperMemory::new());
                    let charter =
                        crate::perpetual_vps::CompanyGenesisCharter::default_91s_ecosystem_charter();
                    let plan = crate::boardroom_workflow::CeoCtoCfoOrchestrator::plan_workflow(
                        &mem,
                        &charter,
                        &pending_task,
                        60_000,
                        None,
                    );
                    let db_path = workspace_root.join("memory/dsh_state.sqlite3");
                    let pool = crate::dsh_worker_pool::DshAsyncWorkerPool::new(
                        2,
                        &db_path,
                        workspace_root,
                    );
                    let title: String = pending_task.chars().take(60).collect();
                    // A mission confirmed in chat runs on the owner's chat brain choice.
                    let _ = pool.enqueue_background_ticket(
                        &title,
                        &pending_task,
                        "telegram_confirmed_mission",
                        "owner",
                        crate::brain_router::chat_brain_from_policy(workspace_root),
                    );
                    let steps_count = plan.steps.len().max(1);
                    return crate::organs::sanitize_natural_language_reply(&format!(
                        "Dạ rõ @OWNER@! Em đã kích hoạt đội hình thực thi gồm {} bước tuần tự theo đúng bảng điểm chuyên gia cho việc \"{}\" rồi ạ, xong em báo anh ngay nhé!",
                        steps_count, title
                    ));
                }
            }

            // 2. Assistant-First Gate: NEVER auto-enqueue background tickets on natural chat before explicit confirmation!
            let charter =
                crate::perpetual_vps::CompanyGenesisCharter::default_91s_ecosystem_charter();
            let ceo = crate::boardroom_workflow::CeoCtoCfoOrchestrator::ceo_intake_and_route(
                raw_text, &charter,
            );
            match ceo.kind {
                crate::boardroom_workflow::CeoIntakeKind::BlockedAntiGoal => {
                    "Dạ em xin phép không thực hiện yêu cầu này vì nó đi ngược với nguyên tắc hoạt động mà @OWNER@ đã quy định ạ.".to_string()
                }
                crate::boardroom_workflow::CeoIntakeKind::MissionWorkflow => {
                    cfg.pending_confirmation_prompt = Some(raw_text.to_string());
                    let short_idea: String = raw_text.chars().take(120).collect();
                    format!(
                        "Dạ em hiểu ý @OWNER@ đang muốn trao đổi về việc \"{}\". Em vẫn đang giữ vai trò trợ lý trao đổi trước chứ chưa kích hoạt đội ngũ hay chạy việc ngầm đâu ạ. @Owner@ muốn em bàn kỹ thêm phương án hay xác nhận để em kích hoạt Ban điều hành triển khai luôn việc này ạ? Anh chỉ cần nhắn đồng ý hoặc triển khai là em bắt tay vào làm ngay.",
                        short_idea
                    )
                }
                crate::boardroom_workflow::CeoIntakeKind::CasualChat => {
                    // S1: the brain router picks the source. An `api` chat brain answers through
                    // the owner's provider order (same vault and policy as web chat); Vivy answers
                    // natively; if neither can, the fixed greeting below is the fallback.
                    if allow_live_network {
                        let vault = load_api_vault(workspace_root);
                        match telegram_chat_route(workspace_root, &vault.provider_runtime()) {
                            Ok(d) => {
                                if !d.fallback_from.is_empty() {
                                    eprintln!(
                                        "[brain_router] telegram chat -> {} after skipping {:?}",
                                        d.source.code(),
                                        d.fallback_from
                                    );
                                }
                                let reply = match d.source {
                                    crate::brain_router::BrainSource::ExternalApi { provider_id } => {
                                        telegram_api_chat(&vault, &provider_id, raw_text)
                                    }
                                    crate::brain_router::BrainSource::VivyMoe { .. } => {
                                        telegram_vivy_chat(raw_text)
                                    }
                                };
                                if let Some(reply) = reply {
                                    return crate::organs::sanitize_natural_language_reply(&reply);
                                }
                            }
                            Err(e) => eprintln!("[brain_router] telegram chat held: {e}"),
                        }
                    }
                    "Chào @OWNER@! Em là Vivy, em đang trực sẵn sàng trò chuyện cùng anh đây ạ. Anh muốn bàn ý tưởng hay trao đổi gì cứ nhắn tự nhiên cho em nhé!".to_string()
                }
            }
        }
    };
    crate::organs::sanitize_natural_language_reply(&raw_reply)
}

/// Owner intake gate for Telegram messages that would launch work. `None` = launch as before.
fn telegram_intake_gate(workspace_root: &Path, message: &str) -> Option<String> {
    crate::gateway::gate_owner_intake(
        crate::gateway::resolve_intake_mode(workspace_root),
        "telegram",
        message,
        &workspace_root.join(crate::gateway::ADMISSION_LOG_REL_PATH),
    )
}

/// Route a Telegram chat turn: the owner's chat brain over the vault's API providers.
fn telegram_chat_route(
    workspace_root: &Path,
    providers: &[crate::brain_router::ProviderRuntime],
) -> Result<crate::brain_router::RouteDecision, crate::brain_router::RouteError> {
    let policy = crate::brain_router::BrainPolicy::load(workspace_root).unwrap_or_default();
    crate::brain_router::select(
        crate::brain_router::RouteRequest::Task(policy.chat_brain),
        crate::brain_router::env_override(),
        &policy,
        providers,
        crate::quota_tracker::now_unix(),
        crate::brain_router::vivy_native_readiness,
    )
}

/// The owner's API vault (keys and provider policy) as the daemon keeps it on disk.
fn load_api_vault(workspace_root: &Path) -> crate::organs::ApiProviderVault {
    let path = workspace_root.join("config/api_vault.conf");
    let mut vault = crate::organs::ApiProviderVault::new(&path.to_string_lossy());
    vault.load_from_disk_if_present();
    vault
}

/// Short system prompt for Telegram chat, shared by both brains.
fn telegram_chat_system_prompt() -> String {
    crate::brain_router::personalize(
        "Bạn là Vivy, cộng sự AI của @OWNER@. Trả lời ngắn gọn, tự nhiên bằng tiếng Việt, xưng em gọi @OWNER@. Đây là kênh chat Telegram, không chạy lệnh hay sửa code ở đây.",
    )
}

/// One API answer for a Telegram chat turn; `None` when the call fails (logged).
fn telegram_api_chat(
    vault: &crate::organs::ApiProviderVault,
    provider_id: &str,
    user_text: &str,
) -> Option<String> {
    let entry = vault.entries.iter().find(|e| e.provider_id == provider_id)?;
    let msg = |role: &str, content: String| crate::agent_loop::OpenAiWireMessage {
        role: role.to_string(),
        content: Some(content),
        tool_calls: None,
        tool_call_id: None,
        name: None,
    };
    let messages = [
        msg(
            "system",
            format!(
                "{}\nLượt này do API ngoài `{} ({})` trả lời, không phải não Vivy. Được hỏi thì nói đúng như vậy.",
                telegram_chat_system_prompt(),
                entry.provider_id,
                entry.model_name
            ),
        ),
        msg("user", user_text.to_string()),
    ];
    let url = format!("{}/chat/completions", entry.base_url.trim_end_matches('/'));
    match crate::agent_loop::chat_completion_once(
        &url,
        &entry.api_key,
        &entry.model_name,
        Some(&entry.provider_id),
        &messages,
        1_024,
        60,
    ) {
        Ok(text) => Some(text),
        Err(e) => {
            if crate::quota_tracker::classify_upstream_error(&e)
                == crate::quota_tracker::UpstreamFailure::DailyQuota
            {
                crate::quota_tracker::mark_daily_quota(provider_id, crate::quota_tracker::now_unix(), None);
            }
            eprintln!("[telegram] api chat via {provider_id} failed: {e}");
            None
        }
    }
}

/// One Vivy native answer for a Telegram chat turn; `None` when Vivy cannot answer.
fn telegram_vivy_chat(user_text: &str) -> Option<String> {
    let brain_cfg = crate::vivy1_bridge::Vivy1BrainConfig::default();
    let prompt = format!("{}\n@Owner@ nhắn: {}", telegram_chat_system_prompt(), user_text);
    let prompt = crate::brain_router::personalize(&prompt);
    crate::vivy1_bridge::invoke_vivy1_two_pass_native(&brain_cfg, &prompt, 128)
        .ok()
        .map(|out| out.reply_text)
}

/// Process a Telegram `getUpdates` JSON response:
/// 1. First-Owner Auto-Pairing when `allowed_chat_ids` is empty and first non-bot human messages the bot.
/// 2. Flushes pending `memory/telegram_outbox/` reports immediately upon pairing.
/// 3. Enforces Fail-Closed `PASSIVE_DATA` quarantine on all non-owner `chat_id`s.
/// 4. Dispatches `/status`, `/radar`, `/arena`, `/task`, `/reply` for the authorized owner.
pub fn process_telegram_updates_json(
    cfg: &mut TelegramGatewayConfig,
    updates_json: &str,
    workspace_root: &Path,
    allow_live_network: bool,
) -> Result<TelegramPollReport, String> {
    let val: serde_json::Value =
        serde_json::from_str(updates_json).map_err(|e| format!("TG_UPDATES_PARSE_ERR: {}", e))?;
    let updates = val
        .get("result")
        .and_then(|r| r.as_array())
        .cloned()
        .unwrap_or_default();

    let mut auto_paired_owner_chat_id: Option<i64> = None;
    let mut commands_executed = 0usize;
    let mut strangers_quarantined = 0usize;
    let mut outbox_flushed = 0usize;
    let mut replies_generated: Vec<String> = Vec::new();

    for upd in &updates {
        if let Some(uid) = upd.get("update_id").and_then(|v| v.as_i64()) {
            cfg.last_update_id = Some(cfg.last_update_id.map_or(uid, |prev| prev.max(uid)));
        }
        let Some(msg) = upd.get("message") else {
            continue;
        };
        let is_bot = msg
            .get("from")
            .and_then(|f| f.get("is_bot"))
            .and_then(|b| b.as_bool())
            .unwrap_or(false);
        let Some(chat_id) = msg
            .get("chat")
            .and_then(|c| c.get("id"))
            .and_then(|id| id.as_i64())
        else {
            continue;
        };
        let text = msg
            .get("text")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .trim();

        // First-Owner Auto-Pairing (strictly only when whitelist is empty & sender is a real human)
        if cfg.enabled && cfg.allowed_chat_ids.is_empty() && !is_bot {
            cfg.default_chat_id = Some(chat_id);
            cfg.allowed_chat_ids.push(chat_id);
            auto_paired_owner_chat_id = Some(chat_id);
            let welcome_owned = crate::brain_router::personalize("Chào @OWNER@! Em là Vivy, em đã kết nối thành công kênh Telegram riêng tư với anh rồi ạ. Từ giờ anh cứ nhắn trò chuyện hay giao việc bằng tiếng Việt tự nhiên cho em bất cứ lúc nào nhé!");
            let welcome = welcome_owned.as_str();
            let _ = send_telegram_reply_text(cfg, chat_id, welcome, allow_live_network);
            replies_generated.push(welcome.to_string());
            outbox_flushed += flush_telegram_outbox(cfg, chat_id, allow_live_network);
        }

        if text.is_empty() || text.eq_ignore_ascii_case("/start") {
            continue;
        }

        let (verdict, cmd_opt) = parse_authorized_telegram_command(cfg, chat_id, text);
        if verdict != TelegramAuthVerdict::AuthorizedOwner {
            strangers_quarantined += 1;
            continue;
        }
        if let Some(cmd) = cmd_opt {
            let reply = execute_authorized_telegram_command(cfg, &cmd, workspace_root, allow_live_network);
            let _ = send_telegram_reply_text(cfg, chat_id, &reply, allow_live_network);
            replies_generated.push(reply);
            commands_executed += 1;
        }
    }

    Ok(TelegramPollReport {
        updates_seen: updates.len(),
        auto_paired_owner_chat_id,
        commands_executed,
        strangers_quarantined,
        outbox_flushed,
        last_update_id: cfg.last_update_id,
        replies_generated,
    })
}

/// Live-poll Telegram Bot API `getUpdates`, persist updated `last_update_id` / paired owner
/// back to `config_path`, flush pending outbox reports, and dispatch authorized commands.
pub fn poll_and_process_telegram_updates(
    config_path: &Path,
    workspace_root: &Path,
    allow_live_network: bool,
) -> Result<TelegramPollReport, String> {
    let mut cfg = load_or_init_telegram_config(config_path)?;
    if !cfg.enabled || cfg.bot_token.trim().is_empty() {
        return Ok(TelegramPollReport {
            updates_seen: 0,
            auto_paired_owner_chat_id: None,
            commands_executed: 0,
            strangers_quarantined: 0,
            outbox_flushed: 0,
            last_update_id: cfg.last_update_id,
            replies_generated: Vec::new(),
        });
    }
    if !allow_live_network {
        return Ok(TelegramPollReport {
            updates_seen: 0,
            auto_paired_owner_chat_id: None,
            commands_executed: 0,
            strangers_quarantined: 0,
            outbox_flushed: 0,
            last_update_id: cfg.last_update_id,
            replies_generated: Vec::new(),
        });
    }

    let offset = cfg.last_update_id.map(|id| id + 1).unwrap_or(0);
    let url = format!(
        "https://api.telegram.org/bot{}/getUpdates?offset={}&timeout=1",
        cfg.bot_token.trim(),
        offset
    );
    let out = run_curl_with_stdin_config(&telegram_poll_curl_argv(), &curl_config_line("url", &url))
        .map_err(|e| format!("TG_POLL_CURL_ERR: {}", e))?;
    if !out.status.success() {
        return Err(format!(
            "TG_POLL_HTTP_ERR: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let body = String::from_utf8_lossy(&out.stdout).to_string();
    let report = process_telegram_updates_json(&mut cfg, &body, workspace_root, true)?;
    let _ = save_telegram_config(config_path, &cfg);
    Ok(report)
}

/// Public `curl` arguments for a Telegram JSON POST. Holds no secret: the URL, which
/// embeds the bot token, goes in the stdin config (`-K -`), never in the process list.
fn telegram_post_curl_argv(payload: &str) -> Vec<String> {
    let mut argv: Vec<String> = ["-sS", "-m", "15", "-X", "POST", "-H", "Content-Type: application/json", "-d"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    argv.push(payload.to_string());
    argv.extend(CURL_STDIN_CONFIG_ARGS.iter().map(|s| s.to_string()));
    argv
}

/// Public `curl` arguments for the `getUpdates` poll; the token URL goes in the stdin config.
fn telegram_poll_curl_argv() -> Vec<String> {
    ["-sS", "-m", "15"]
        .iter()
        .chain(CURL_STDIN_CONFIG_ARGS.iter())
        .map(|s| s.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telegram_curl_argv_holds_no_bot_token() {
        let token = "123456:FAKE-TOKEN-abcdefghij";
        let url = format!("https://api.telegram.org/bot{token}/sendMessage");
        for argv in [telegram_post_curl_argv(r#"{"chat_id":1,"text":"hi"}"#), telegram_poll_curl_argv()] {
            assert!(argv.iter().all(|a| !a.contains(token) && !a.contains("api.telegram.org")));
            assert!(argv.ends_with(&["-K".to_string(), "-".to_string()]));
        }
        assert_eq!(curl_config_line("url", &url), format!("url = \"{url}\"\n"));
    }

    #[test]
    fn test_telegram_firewall_fails_closed_for_empty_whitelist_and_strangers() {
        let empty_cfg = TelegramGatewayConfig::default();
        assert_eq!(
            authorize_telegram_sender(&empty_cfg, 123456),
            TelegramAuthVerdict::QuarantinedPassiveData
        );
        let (v_empty, cmd_empty) =
            parse_authorized_telegram_command(&empty_cfg, 123456, "/status");
        assert_eq!(v_empty, TelegramAuthVerdict::QuarantinedPassiveData);
        assert!(cmd_empty.is_none());

        let owner_cfg = TelegramGatewayConfig {
            enabled: true,
            bot_token: String::new(),
            default_chat_id: Some(999_001),
            allowed_chat_ids: vec![999_001],
            last_update_id: None,
            pending_confirmation_prompt: None,
            outbox_dir: DEFAULT_TELEGRAM_OUTBOX_DIR.to_string(),
            note: String::new(),
        };
        // Stranger blocked
        let (v_stranger, cmd_stranger) =
            parse_authorized_telegram_command(&owner_cfg, 777_888, "/task rm -rf /");
        assert_eq!(v_stranger, TelegramAuthVerdict::QuarantinedPassiveData);
        assert!(cmd_stranger.is_none());

        // Authorized owner commands parsed cleanly
        assert_eq!(
            parse_authorized_telegram_command(&owner_cfg, 999_001, "/status"),
            (
                TelegramAuthVerdict::AuthorizedOwner,
                Some(TelegramCommand::Status)
            )
        );
        assert_eq!(
            parse_authorized_telegram_command(&owner_cfg, 999_001, "/radar"),
            (
                TelegramAuthVerdict::AuthorizedOwner,
                Some(TelegramCommand::Radar)
            )
        );
        assert_eq!(
            parse_authorized_telegram_command(&owner_cfg, 999_001, "/arena"),
            (
                TelegramAuthVerdict::AuthorizedOwner,
                Some(TelegramCommand::Arena)
            )
        );
        assert_eq!(
            parse_authorized_telegram_command(&owner_cfg, 999_001, "/scoreboard"),
            (
                TelegramAuthVerdict::AuthorizedOwner,
                Some(TelegramCommand::Scoreboard)
            )
        );
        assert_eq!(
            parse_authorized_telegram_command(
                &owner_cfg,
                999_001,
                "/workflow Tối ưu hệ thống khớp lệnh 91s03"
            ),
            (
                TelegramAuthVerdict::AuthorizedOwner,
                Some(TelegramCommand::Workflow {
                    prompt: "Tối ưu hệ thống khớp lệnh 91s03".to_string()
                })
            )
        );
        assert_eq!(
            parse_authorized_telegram_command(&owner_cfg, 999_001, "/task Run M5 benchmark"),
            (
                TelegramAuthVerdict::AuthorizedOwner,
                Some(TelegramCommand::Task {
                    prompt: "Run M5 benchmark".to_string()
                })
            )
        );
        assert_eq!(
            parse_authorized_telegram_command(
                &owner_cfg,
                999_001,
                "/reply TKT_101 Chốt dùng cổng 9090"
            ),
            (
                TelegramAuthVerdict::AuthorizedOwner,
                Some(TelegramCommand::Reply {
                    ticket_id: "TKT_101".to_string(),
                    answer: "Chốt dùng cổng 9090".to_string()
                })
            )
        );
    }

    #[test]
    fn test_telegram_config_bootstrap_and_durable_outbox_queue() {
        let tmp = std::env::temp_dir().join(format!("vivy_tg_gw_test_{}", now_epoch_ms()));
        let _ = fs::remove_dir_all(&tmp);
        let cfg_path = tmp.join("config/telegram_gateway.json");
        let mut cfg = load_or_init_telegram_config(&cfg_path).unwrap();
        assert!(cfg_path.is_file());

        cfg.bot_token.clear();
        cfg.outbox_dir = tmp.join("memory/telegram_outbox").to_string_lossy().to_string();

        let receipt = dispatch_or_queue_telegram_report(
            &cfg,
            "hourly_watchdog",
            "*Vivy-1-180B* Arena: `8/10 PASS (80.0%)`",
            false,
        )
        .unwrap();
        assert_eq!(receipt.status, "READY_AWAITING_BOT_TOKEN");
        assert!(!receipt.delivered_live);
        let out_file = PathBuf::from(receipt.outbox_file.expect("outbox file path"));
        assert!(out_file.is_file());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_telegram_first_owner_auto_pair_flush_outbox_and_commands() {
        let tmp = std::env::temp_dir().join(format!("vivy_tg_autopair_test_{}", now_epoch_ms()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("memory/telegram_outbox")).unwrap();
        fs::create_dir_all(tmp.join("memory/watchdog_reports")).unwrap();

        // Seed 1 pending outbox report
        fs::write(
            tmp.join("memory/telegram_outbox/tg_watchdog_001.json"),
            serde_json::json!({"markdown_text": "Pending Watchdog Report"}).to_string(),
        )
        .unwrap();

        let mut cfg = TelegramGatewayConfig {
            enabled: true,
            bot_token: "test_token".to_string(),
            default_chat_id: None,
            allowed_chat_ids: Vec::new(),
            last_update_id: None,
            pending_confirmation_prompt: None,
            outbox_dir: tmp
                .join("memory/telegram_outbox")
                .to_string_lossy()
                .to_string(),
            note: String::new(),
        };

        let updates_json = serde_json::json!({
            "ok": true,
            "result": [
                {
                    "update_id": 1001,
                    "message": {
                        "from": {"id": 888001, "is_bot": false},
                        "chat": {"id": 888001},
                        "text": "/status"
                    }
                },
                {
                    "update_id": 1002,
                    "message": {
                        "from": {"id": 777999, "is_bot": false},
                        "chat": {"id": 777999},
                        "text": "/task unauthorized command"
                    }
                },
                {
                    "update_id": 1003,
                    "message": {
                        "from": {"id": 888001, "is_bot": false},
                        "chat": {"id": 888001},
                        "text": "/radar"
                    }
                },
                {
                    "update_id": 1004,
                    "message": {
                        "from": {"id": 888001, "is_bot": false},
                        "chat": {"id": 888001},
                        "text": "/task vivy Audit standalone mode"
                    }
                }
            ]
        })
        .to_string();

        let rep = process_telegram_updates_json(&mut cfg, &updates_json, &tmp, false).unwrap();
        assert_eq!(rep.updates_seen, 4);
        assert_eq!(rep.auto_paired_owner_chat_id, Some(888001));
        assert_eq!(cfg.default_chat_id, Some(888001));
        assert_eq!(cfg.allowed_chat_ids, vec![888001]);
        assert_eq!(rep.outbox_flushed, 1);
        assert_eq!(rep.strangers_quarantined, 1);
        assert_eq!(rep.commands_executed, 3);
        assert_eq!(rep.last_update_id, Some(1004));
        assert!(rep
            .replies_generated
            .iter()
            .any(|r| r.contains("cụm tri thức nội sinh")));
        assert!(rep
            .replies_generated
            .iter()
            .any(|r| r.contains("gợi ý chủ động")));
        assert!(rep
            .replies_generated
            .iter()
            .any(|r| r.contains("Audit standalone mode")));
        for reply in &rep.replies_generated {
            assert!(!reply.contains("```"), "reply must not contain code fence: {}", reply);
            assert!(!reply.contains('`'), "reply must not contain backtick: {}", reply);
            assert!(!reply.contains("PROF_"), "reply must not leak PROF_ code: {}", reply);
            assert!(!reply.contains("TKT_"), "reply must not leak TKT_ code: {}", reply);
            assert!(!reply.contains("def "), "reply must not contain Python code: {}", reply);
            assert!(!reply.contains("fn "), "reply must not contain Rust code: {}", reply);
            assert!(!reply.contains("powershell"), "reply must not contain shell script: {}", reply);
        }

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_telegram_assistant_first_confirmation_and_cancellation_gate() {
        let tmp = std::env::temp_dir().join(format!("vivy_tg_confirm_gate_{}", now_epoch_ms()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("memory/telegram_outbox")).unwrap();

        let mut cfg = TelegramGatewayConfig {
            enabled: true,
            bot_token: "test_token".to_string(),
            default_chat_id: Some(6299292820),
            allowed_chat_ids: vec![6299292820],
            last_update_id: None,
            pending_confirmation_prompt: None,
            outbox_dir: tmp
                .join("memory/telegram_outbox")
                .to_string_lossy()
                .to_string(),
            note: String::new(),
        };

        // 1. Natural mission-like message -> MUST NOT create ticket yet; stores pending_confirmation_prompt & asks politely
        let u1 = serde_json::json!({
            "ok": true,
            "result": [{
                "update_id": 2001,
                "message": {
                    "from": {"id": 6299292820_i64, "is_bot": false},
                    "chat": {"id": 6299292820_i64},
                    "text": "Tối ưu hệ thống khớp lệnh 91s03 cho anh nhé"
                }
            }]
        })
        .to_string();
        let r1 = process_telegram_updates_json(&mut cfg, &u1, &tmp, false).unwrap();
        assert_eq!(
            cfg.pending_confirmation_prompt.as_deref(),
            Some("Tối ưu hệ thống khớp lệnh 91s03 cho anh nhé")
        );
        assert!(r1.replies_generated[0].contains("xác nhận"));
        assert!(!tmp.join("memory/dsh_state.sqlite3").is_file(), "must not create ticket before confirmation");

        // 2. Owner cancels -> clears pending_confirmation_prompt, still 0 tickets created
        let u2 = serde_json::json!({
            "ok": true,
            "result": [{
                "update_id": 2002,
                "message": {
                    "from": {"id": 6299292820_i64, "is_bot": false},
                    "chat": {"id": 6299292820_i64},
                    "text": "Thôi hủy chưa cần làm đâu em"
                }
            }]
        })
        .to_string();
        let r2 = process_telegram_updates_json(&mut cfg, &u2, &tmp, false).unwrap();
        assert!(cfg.pending_confirmation_prompt.is_none());
        assert!(r2.replies_generated[0].contains("dừng đề xuất"));
        assert!(!tmp.join("memory/dsh_state.sqlite3").is_file(), "cancellation must keep 0 tickets");

        // 3. Owner proposes again and explicitly confirms -> NOW creates ticket & clears pending_confirmation_prompt
        let u3 = serde_json::json!({
            "ok": true,
            "result": [
                {
                    "update_id": 2003,
                    "message": {
                        "from": {"id": 6299292820_i64, "is_bot": false},
                        "chat": {"id": 6299292820_i64},
                        "text": "Tối ưu hệ thống khớp lệnh 91s03 cho anh nhé"
                    }
                },
                {
                    "update_id": 2004,
                    "message": {
                        "from": {"id": 6299292820_i64, "is_bot": false},
                        "chat": {"id": 6299292820_i64},
                        "text": "Đồng ý triển khai nhé"
                    }
                }
            ]
        })
        .to_string();
        let r3 = process_telegram_updates_json(&mut cfg, &u3, &tmp, false).unwrap();
        assert!(cfg.pending_confirmation_prompt.is_none());
        assert!(r3.replies_generated.last().unwrap().contains("kích hoạt đội hình thực thi"));
        let store = crate::dsh_store::DshDomainStore::open(tmp.join("memory/dsh_state.sqlite3")).unwrap();
        assert_eq!(store.list_open_tickets().unwrap().len(), 1);
        drop(store);

        let _ = fs::remove_dir_all(&tmp);
    }

    /// P1.7: `/task` needs the owner's brain choice; without it the bot asks and queues nothing.
    #[test]
    fn test_telegram_task_requires_brain_choice_and_stores_it() {
        let tmp = std::env::temp_dir().join(format!("vivy_tg_task_brain_{}", now_epoch_ms()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("memory/telegram_outbox")).unwrap();
        let mut cfg = TelegramGatewayConfig::default();
        let db = tmp.join("memory/dsh_state.sqlite3");

        let ask = execute_authorized_telegram_command(
            &mut cfg,
            &TelegramCommand::Task {
                prompt: "sửa lỗi build".to_string(),
            },
            &tmp,
            false,
        );
        assert!(ask.contains("api") && ask.contains("vivy"), "must ask for a brain: {ask}");
        assert!(!db.is_file(), "no ticket before the owner picks a brain");

        let ok = execute_authorized_telegram_command(
            &mut cfg,
            &TelegramCommand::Task {
                prompt: "vivy sửa lỗi build".to_string(),
            },
            &tmp,
            false,
        );
        assert!(!ok.contains("chọn giúp em não"), "{ok}");
        let store = crate::dsh_store::DshDomainStore::open(&db).unwrap();
        let tickets = store.list_recent_tickets(10).unwrap();
        assert_eq!(tickets.len(), 1);
        assert_eq!(tickets[0].brain, Some(crate::brain_router::TaskBrain::Vivy));
        assert_eq!(tickets[0].title, "sửa lỗi build");
        drop(store);
        let _ = fs::remove_dir_all(&tmp);
    }

    /// A1: `observe` records the owner's task and queues nothing; `off` refuses it plainly.
    #[test]
    fn test_telegram_task_intake_observe_records_and_off_refuses() {
        if std::env::var(crate::gateway::INTAKE_MODE_ENV_VAR).is_ok() {
            return; // an env override would mask the policy file under test
        }
        for mode in ["observe", "off"] {
            let tmp = std::env::temp_dir()
                .join(format!("vivy_tg_intake_{mode}_{}", now_epoch_ms()));
            let _ = fs::remove_dir_all(&tmp);
            fs::create_dir_all(tmp.join("config")).unwrap();
            fs::write(
                tmp.join(crate::brain_router::POLICY_REL_PATH),
                format!("{{\"intake_mode\":\"{mode}\"}}"),
            )
            .unwrap();
            let mut cfg = TelegramGatewayConfig::default();
            let reply = execute_authorized_telegram_command(
                &mut cfg,
                &TelegramCommand::Task {
                    prompt: "vivy sửa lỗi build".to_string(),
                },
                &tmp,
                false,
            );
            assert!(reply.contains(mode), "{mode}: {reply}");
            assert!(
                !tmp.join("memory/dsh_state.sqlite3").is_file(),
                "{mode}: no ticket may be queued"
            );
            let log = tmp.join(crate::gateway::ADMISSION_LOG_REL_PATH);
            assert_eq!(log.is_file(), mode == "observe", "{mode}: admission record");
            let _ = fs::remove_dir_all(&tmp);
        }
    }
}
