//! `re-organ` — CLI của cơ quan dịch ngược Vivy-OPC.
//!
//! ```text
//! re-organ catalog <out_dir>                         danh mục dạng máy: re_tools.vrtool + re_tools.opc64
//! re-organ parity  <craft_cli_commands.json>         đối chiếu năng lực với craft-anything-cli gốc
//! re-organ call    <tool> [--target P] [--params JSON] [--max-risk N] [--consent] [--clean-room] [--receipts F]
//! re-organ cfg     <binary> [--options JSON] [--receipts F]      = organ_elf_pe_cfg_disasm
//! ```
//! Kết quả công cụ in ra stdout dạng JSON (dữ liệu thụ động); mã thoát 0 = công cụ chạy xong,
//! 1 = công cụ báo lỗi, 2 = cổng rủi ro từ chối, 64 = sai cú pháp.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};
use vivy_re_organ::{Approval, ReOrgan, ReceiptStatus, encode_vrtool};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("catalog") if args.len() == 2 => catalog(Path::new(&args[1])),
        Some("parity") if args.len() == 2 => parity(Path::new(&args[1])),
        Some("call") if args.len() >= 2 => call(&args[1], &args[2..]),
        Some("cfg") if args.len() >= 2 => cfg(Path::new(&args[1]), &args[2..]),
        _ => {
            eprintln!("usage: re-organ catalog|parity|call|cfg (xem đầu file main.rs)");
            ExitCode::from(64)
        }
    }
}

/// In ra stdout, bỏ qua lỗi ống bị đóng (ví dụ `| head`) thay vì panic.
fn emit(v: &impl std::fmt::Display) {
    let _ = writeln!(std::io::stdout().lock(), "{v}");
}

fn flag<'a>(rest: &'a [String], name: &str) -> Option<&'a str> {
    rest.iter()
        .position(|a| a == name)
        .and_then(|i| rest.get(i + 1))
        .map(String::as_str)
}

fn catalog(out_dir: &Path) -> ExitCode {
    let organ = ReOrgan::new(true);
    let entries = organ.catalog();
    let vrtool = encode_vrtool(&entries);
    let mut opc = Vec::with_capacity(entries.len() * 64);
    for (i, e) in entries.iter().enumerate() {
        opc.extend_from_slice(&e.to_opc_tool_slot(u16::try_from(i + 1).unwrap_or(u16::MAX)));
    }
    if let Err(e) = std::fs::create_dir_all(out_dir)
        .and_then(|()| std::fs::write(out_dir.join("re_tools.vrtool"), &vrtool))
        .and_then(|()| std::fs::write(out_dir.join("re_tools.opc64"), &opc))
    {
        eprintln!("re-organ: {e}");
        return ExitCode::FAILURE;
    }
    let mut risk = [0usize; 4];
    let mut sets: BTreeMap<&str, usize> = BTreeMap::new();
    for e in &entries {
        risk[usize::from(e.risk_tier.min(3))] += 1;
        *sets.entry(e.toolset.as_str()).or_default() += 1;
    }
    emit(
        &json!({"tools": entries.len(), "vrtool_bytes": vrtool.len(), "opc64_bytes": opc.len(),
               "risk": {"R0": risk[0], "R1": risk[1], "R2": risk[2], "R3": risk[3]}, "toolsets": sets}),
    );
    ExitCode::SUCCESS
}

fn parity(reference: &Path) -> ExitCode {
    let raw = match std::fs::read_to_string(reference) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("re-organ: {e}");
            return ExitCode::FAILURE;
        }
    };
    let Ok(Value::Array(refs)) = serde_json::from_str::<Value>(&raw) else {
        eprintln!("re-organ: reference is not a JSON array");
        return ExitCode::FAILURE;
    };
    let organ = ReOrgan::new(true);
    let mine: BTreeMap<String, String> = organ
        .catalog()
        .into_iter()
        .map(|e| (e.id, e.toolset))
        .collect();
    let theirs: BTreeMap<String, String> = refs
        .iter()
        .filter_map(|r| {
            Some((
                r["tool"].as_str()?.to_string(),
                r["toolset"].as_str()?.to_string(),
            ))
        })
        .collect();
    let missing: Vec<_> = theirs
        .iter()
        .filter(|(k, _)| !mine.contains_key(*k))
        .map(|(k, v)| json!({"tool": k, "toolset": v}))
        .collect();
    let extra: Vec<_> = mine.keys().filter(|k| !theirs.contains_key(*k)).collect();
    let mut missing_by_set: BTreeMap<String, usize> = BTreeMap::new();
    for m in &missing {
        *missing_by_set
            .entry(m["toolset"].as_str().unwrap_or("").to_string())
            .or_default() += 1;
    }
    emit(
        &json!({"reference_tools": theirs.len(), "organ_tools": mine.len(), "shared": theirs.len() - missing.len(),
               "missing_in_organ": missing.len(), "missing_by_toolset": missing_by_set, "missing": missing, "extra_in_organ": extra}),
    );
    ExitCode::SUCCESS
}

fn receipts_path(rest: &[String]) -> Option<PathBuf> {
    flag(rest, "--receipts").map(PathBuf::from)
}

fn call(tool: &str, rest: &[String]) -> ExitCode {
    let params = match flag(rest, "--params").map(serde_json::from_str::<Value>) {
        Some(Ok(v)) => v,
        Some(Err(e)) => {
            eprintln!("re-organ: --params is not JSON: {e}");
            return ExitCode::from(64);
        }
        None => json!({}),
    };
    let approval = Approval {
        max_risk: flag(rest, "--max-risk")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
        consent: rest.iter().any(|a| a == "--consent"),
        deep: !rest.iter().any(|a| a == "--clean-room"),
    };
    let mut organ = ReOrgan::new(approval.deep);
    if let Some(p) = receipts_path(rest) {
        organ = organ.with_receipts(p);
    }
    let target = flag(rest, "--target").map(PathBuf::from);
    let r = organ.call(tool, params, target.as_deref(), approval);
    emit(&r.output);
    match r.receipt.status {
        ReceiptStatus::Ok => ExitCode::SUCCESS,
        ReceiptStatus::DeniedRisk => ExitCode::from(2),
        ReceiptStatus::ToolError | ReceiptStatus::UnknownTool => ExitCode::FAILURE,
    }
}

fn cfg(target: &Path, rest: &[String]) -> ExitCode {
    let options = flag(rest, "--options")
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_else(|| json!({}));
    let mut organ = ReOrgan::new(true);
    if let Some(p) = receipts_path(rest) {
        organ = organ.with_receipts(p);
    }
    let report = organ.elf_pe_cfg_disasm(target, &options);
    let ok = report["receipts"]
        .as_array()
        .is_some_and(|r| r.iter().all(|x| x["status"] == 0));
    emit(&report);
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
