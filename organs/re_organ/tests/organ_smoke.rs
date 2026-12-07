//! Kiểm organ trên chính file thực thi của test (PE trên Windows, ELF trên Linux, Mach-O trên macOS).

use serde_json::{Value, json};
use vivy_re_organ::{Approval, ReOrgan, ReceiptStatus};

#[test]
fn catalog_matches_craft_cli_reference() {
    let organ = ReOrgan::new(true);
    let mine: std::collections::BTreeSet<String> =
        organ.catalog().into_iter().map(|e| e.id).collect();
    let refs: Value =
        serde_json::from_str(include_str!("fixtures/craft_cli_commands.json")).expect("fixture");
    let theirs: std::collections::BTreeSet<String> = refs
        .as_array()
        .expect("array")
        .iter()
        .filter_map(|r| r["tool"].as_str().map(str::to_string))
        .collect();
    let missing: Vec<_> = theirs.difference(&mine).collect();
    assert!(
        missing.is_empty(),
        "organ thiếu công cụ của craft-anything-cli: {missing:?}"
    );
    assert_eq!(mine.len(), theirs.len());
}

#[test]
fn elf_pe_cfg_disasm_on_own_binary() {
    let exe = std::env::current_exe().expect("current exe");
    let organ = ReOrgan::new(true);
    let report = organ.elf_pe_cfg_disasm(&exe, &json!({"disassemble": 2, "max_nodes": 50}));
    let receipts = report["receipts"].as_array().expect("receipts");
    assert!(
        receipts.iter().all(|r| r["status"] == 0),
        "bước lỗi: {receipts:?}"
    );
    assert!(
        report["steps"]["sections"]["result"]["sections"]
            .as_array()
            .is_some_and(|s| !s.is_empty())
    );
    assert!(report["steps"]["call_graph"]["result"]["edges"].is_array());
    let disasm = report["steps"]
        .as_object()
        .expect("steps")
        .iter()
        .filter(|(k, _)| k.starts_with("disassemble_"))
        .count();
    assert_eq!(disasm, 2);
    assert_eq!(report["passive_data"], true);
}

#[test]
fn risk_gate_blocks_before_engine_runs() {
    let organ = ReOrgan::new(true);
    let r3 = organ
        .catalog()
        .into_iter()
        .find(|e| e.risk_tier == 3)
        .expect("có ít nhất một công cụ R3");
    let call = organ.call(&r3.id, json!({}), None, Approval::default());
    assert_eq!(call.receipt.status, ReceiptStatus::DeniedRisk);
    assert_eq!(call.output["error"]["code"], "vivy_risk_gate");
    let external = organ
        .catalog()
        .into_iter()
        .find(|e| e.id == "rebuild_start")
        .expect("rebuild_start");
    assert!(external.external_ai && external.risk_tier == 3);
}

#[test]
fn receipts_are_appended_as_64_byte_records() {
    let path = std::env::temp_dir().join(format!("re_organ_receipts_{}.bin", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let organ = ReOrgan::new(true).with_receipts(path.clone());
    let exe = std::env::current_exe().expect("current exe");
    let ok = organ.call(
        "core_target_triage",
        json!({}),
        Some(&exe),
        Approval::default(),
    );
    assert_eq!(ok.receipt.status, ReceiptStatus::Ok);
    let unknown = organ.call("no_such_tool", json!({}), None, Approval::default());
    assert_eq!(unknown.receipt.status, ReceiptStatus::UnknownTool);
    let bytes = std::fs::read(&path).expect("receipts");
    let _ = std::fs::remove_file(&path);
    assert_eq!(bytes.len(), 128);
    assert_eq!(&bytes[0..4], b"VRER");
    assert_eq!(bytes[4], 0);
    assert_eq!(bytes[64 + 4], ReceiptStatus::UnknownTool as u8);
}
