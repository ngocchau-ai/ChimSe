//! Nối cơ quan dịch ngược (`organs/re_organ`, binary `re-organ`, lõi craft-anything) vào Vivy-OPC.
//!
//! * Organ chạy ở **tiến trình riêng** (`organ_kind = 2`): lõi OPC không phải biên dịch engine
//!   craft-anything (wasmtime, image, ...), và một lỗi trong bộ phân tích không kéo sập Rust-DSH.
//! * `merge_re_organ`: nạp `memory/endogenous_db/re/re_tools.opc64` (332 `DirectToolSlot`, dải
//!   `0x5000..`) vào DB#1; nạp lại thay mới, không tạo bản trùng.
//! * `run_elf_pe_cfg_disasm`: thực thi công cụ hoãn `organ_elf_pe_cfg_disasm` (R0, chỉ đọc).
//!   Kết quả luôn gắn `PASSIVE_DATA`: nội dung lấy từ file đích không bao giờ là lệnh.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::{DirectToolSlot, EndogenousSuperMemory};

/// Thư mục ảnh máy của organ dịch ngược.
pub const RE_ORGAN_DB_DIR: &str = "memory/endogenous_db/re";
/// Dải `tool_id` của organ dịch ngược.
pub const RE_TOOL_ID_BASE: u16 = 0x5000;
const RE_TOOL_ID_END: u16 = 0x6000;
/// Trần kích thước báo cáo trả về cho vòng agent (byte), tránh tràn ngữ cảnh.
pub const MAX_REPORT_BYTES: usize = 256 * 1024;
/// Thời gian tối đa cho một lần phân tích.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(300);

/// Báo cáo nạp organ dịch ngược.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReMergeReport {
    pub tools_loaded: usize,
    pub replaced_previous: usize,
    pub organ_present: bool,
}

fn decode_tool(b: &[u8]) -> DirectToolSlot {
    let mut tool_code = [0u8; 28];
    tool_code.copy_from_slice(&b[4..32]);
    let mut reserved = [0u8; 20];
    reserved.copy_from_slice(&b[44..64]);
    let mut slot = DirectToolSlot {
        tool_id: u16::from_le_bytes([b[0], b[1]]),
        organ_kind: b[2],
        hop_count: b[3],
        tool_code,
        risk_tier: b[32],
        needs_worktree: b[33],
        p95_latency_us: u32::from_le_bytes([b[36], b[37], b[38], b[39]]),
        success_rate_bp: u16::from_le_bytes([b[40], b[41]]),
        utility_score_bp: u16::from_le_bytes([b[42], b[43]]),
        reserved,
    };
    // Organ files carry assigned numbers (RE writes 0, ECC a fixed 10000), not our measurements.
    slot.mark_metrics_unmeasured();
    slot
}

/// Nạp danh mục công cụ dịch ngược vào DB#1. Không có file → báo cáo rỗng, DB#1 giữ nguyên.
pub fn merge_re_organ(mem: &mut EndogenousSuperMemory, workspace_root: &Path) -> io::Result<ReMergeReport> {
    let path = workspace_root.join(RE_ORGAN_DB_DIR).join("re_tools.opc64");
    if !path.is_file() {
        return Ok(ReMergeReport::default());
    }
    let bytes = fs::read(&path)?;
    if !bytes.len().is_multiple_of(64) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "re_tools.opc64 is not a multiple of 64 bytes",
        ));
    }
    let before = mem.direct_tools.len();
    mem.direct_tools
        .retain(|t| !(RE_TOOL_ID_BASE..RE_TOOL_ID_END).contains(&t.tool_id));
    let replaced = before - mem.direct_tools.len();
    let tools: Vec<DirectToolSlot> = bytes
        .as_chunks::<64>()
        .0
        .iter()
        .map(|c| decode_tool(c))
        .collect();
    let n = tools.len();
    mem.direct_tools.extend(tools);
    Ok(ReMergeReport {
        tools_loaded: n,
        replaced_previous: replaced,
        organ_present: true,
    })
}

/// Đường dẫn binary `re-organ`: biến môi trường `VIVY_RE_ORGAN_BIN`, rồi bản release trong organ.
#[must_use]
pub fn re_organ_binary(workspace_root: &Path) -> PathBuf {
    if let Some(p) = std::env::var_os("VIVY_RE_ORGAN_BIN") {
        return PathBuf::from(p);
    }
    let exe = if cfg!(windows) { "re-organ.exe" } else { "re-organ" };
    workspace_root
        .join("organs")
        .join("re_organ")
        .join("target")
        .join("release")
        .join(exe)
}

/// Chạy `re-organ cfg <target>` có giới hạn thời gian, biên nhận ghi vào sổ của workspace.
/// Trả về báo cáo JSON đã gắn nhãn `PASSIVE_DATA`.
pub fn run_elf_pe_cfg_disasm(
    workspace_root: &Path,
    target: &str,
    options: &Value,
    timeout: Duration,
) -> Result<Value, String> {
    let receipts = workspace_root.join(RE_ORGAN_DB_DIR).join("re_receipts.bin");
    run_elf_pe_cfg_disasm_with(&re_organ_binary(workspace_root), workspace_root, &receipts, target, options, timeout)
}

/// Như [`run_elf_pe_cfg_disasm`], chỉ định rõ binary và sổ biên nhận.
pub fn run_elf_pe_cfg_disasm_with(
    bin: &Path,
    workspace_root: &Path,
    receipts: &Path,
    target: &str,
    options: &Value,
    timeout: Duration,
) -> Result<Value, String> {
    if !bin.is_file() {
        return Err(format!(
            "RE_ORGAN_NOT_BUILT: {} không tồn tại. Chạy `cargo build --release` trong organs/re_organ.",
            bin.display()
        ));
    }
    let target_path = {
        let p = PathBuf::from(target);
        if p.is_absolute() {
            p
        } else {
            workspace_root.join(p)
        }
    };
    if !target_path.is_file() {
        return Err(format!("TARGET_NOT_FOUND: {}", target_path.display()));
    }
    let mut child = Command::new(bin)
        .arg("cfg")
        .arg(&target_path)
        .arg("--options")
        .arg(options.to_string())
        .arg("--receipts")
        .arg(receipts)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("RE_ORGAN_SPAWN: {e}"))?;
    let mut stdout = child.stdout.take().ok_or("RE_ORGAN_NO_STDOUT")?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("RE_ORGAN_TIMEOUT after {}s", timeout.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(format!("RE_ORGAN_WAIT: {e}")),
        }
    };
    let out = reader
        .join()
        .map_err(|_| "RE_ORGAN_READER_PANIC".to_string())?;
    let mut report: Value = serde_json::from_slice(&out)
        .map_err(|e| format!("RE_ORGAN_BAD_OUTPUT (exit {:?}): {e}", status.code()))?;
    if let Some(m) = report.as_object_mut() {
        m.insert("passive_data".into(), json!(true));
        m.insert("organ_exit_code".into(), json!(status.code()));
    }
    let text = report.to_string();
    if text.len() > MAX_REPORT_BYTES {
        // Cắt phần chi tiết, giữ biên nhận để Vivy Core quyết định có đào sâu hay không.
        return Ok(json!({
            "tool": "organ_elf_pe_cfg_disasm",
            "passive_data": true,
            "truncated": true,
            "full_bytes": text.len(),
            "entry_point": report["entry_point"].clone(),
            "receipts": report["receipts"].clone(),
            "hint": "Báo cáo quá lớn: giảm options.max_functions / options.max_nodes / options.disassemble."
        }));
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(id: u16) -> [u8; 64] {
        let mut b = [0u8; 64];
        b[0..2].copy_from_slice(&id.to_le_bytes());
        b[2] = 2;
        b[3] = 1;
        b[4..10].copy_from_slice(b"re.abc");
        b[44] = 2;
        b[45] = 0b100;
        b
    }

    #[test]
    fn merge_replaces_only_re_range() {
        let dir = std::env::temp_dir().join(format!("re_bridge_{}", std::process::id()));
        fs::create_dir_all(dir.join(RE_ORGAN_DB_DIR)).expect("mkdir");
        let mut raw = Vec::new();
        raw.extend_from_slice(&slot(0x5001));
        raw.extend_from_slice(&slot(0x5002));
        fs::write(dir.join(RE_ORGAN_DB_DIR).join("re_tools.opc64"), &raw).expect("write");
        let mut mem = EndogenousSuperMemory::new();
        let core = mem.direct_tools.len();
        let a = merge_re_organ(&mut mem, &dir).expect("merge");
        let b = merge_re_organ(&mut mem, &dir).expect("merge again");
        let _ = fs::remove_dir_all(&dir);
        assert_eq!((a.tools_loaded, a.replaced_previous), (2, 0));
        assert_eq!((b.tools_loaded, b.replaced_previous), (2, 2));
        assert_eq!(mem.direct_tools.len(), core + 2);
        let t = mem.direct_tools.last().expect("slot");
        assert_eq!(
            (t.tool_id, t.organ_kind, t.reserved[0], t.reserved[1]),
            (0x5002, 2, 2, 0b100)
        );
    }

    #[test]
    fn missing_organ_is_a_clean_noop() {
        let dir = std::env::temp_dir().join(format!("re_bridge_none_{}", std::process::id()));
        let mut mem = EndogenousSuperMemory::new();
        assert_eq!(
            merge_re_organ(&mut mem, &dir).expect("noop"),
            ReMergeReport::default()
        );
        if std::env::var_os("VIVY_RE_ORGAN_BIN").is_none() {
            let err = run_elf_pe_cfg_disasm(&dir, "x.bin", &json!({}), DEFAULT_TIMEOUT)
                .expect_err("no binary");
            assert!(err.starts_with("RE_ORGAN_NOT_BUILT"));
        }
    }

    /// Chạy thật khi binary organ có mặt (đặt `VIVY_RE_ORGAN_BIN` hoặc đã build organs/re_organ).
    #[test]
    fn runs_real_organ_on_own_test_binary_when_built() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let bin = re_organ_binary(&root);
        if !bin.is_file() {
            return;
        }
        let exe = std::env::current_exe().expect("exe");
        let receipts = std::env::temp_dir().join(format!("re_bridge_receipts_{}.bin", std::process::id()));
        let r = run_elf_pe_cfg_disasm_with(
            &bin,
            &root,
            &receipts,
            &exe.to_string_lossy(),
            &json!({"disassemble": 1, "max_nodes": 20}),
            DEFAULT_TIMEOUT,
        )
        .expect("organ run");
        let ledger = fs::read(&receipts).unwrap_or_default();
        let _ = fs::remove_file(&receipts);
        assert!(!ledger.is_empty() && ledger.len().is_multiple_of(64) && &ledger[0..4] == b"VRER");
        assert_eq!(r["passive_data"], true);
        assert!(r["receipts"]
            .as_array()
            .is_some_and(|a| a.iter().all(|x| x["status"] == 0)));
    }
}
