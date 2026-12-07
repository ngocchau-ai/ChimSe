//! Phát lại bộ ca rust-anything ghi từ bản JS gốc của ECC lên chính sách Rust trong organ.
//! Chỉ các ca đối số là chuỗi (đúng kiểu hook thật nhận); ca lỗi kiểu đã được cổng rust-anything
//! kiểm ở crate port riêng.

use serde_json::Value;
use vivy_ecc_organ::hooks::policy;

#[test]
fn recorded_original_behaviour_still_matches() {
    let data = include_str!("fixtures/policy_cases.jsonl");
    let mut checked = 0usize;
    for line in data.lines().filter(|l| !l.trim().is_empty()) {
        let case: Value = serde_json::from_str(line).expect("valid jsonl");
        let (Some(func), Some(Value::String(arg)), Some(Value::Bool(expected))) = (
            case.get("fn").and_then(Value::as_str),
            case.get("args").and_then(|a| a.get(0)).cloned(),
            case.get("ok").cloned(),
        ) else {
            continue;
        };
        let got = match func {
            "isProtectedConfigPath" => policy::protected_config_name(&arg),
            "isSuspiciousDocPath" => policy::suspicious_doc_name(&arg),
            "isGitPushCommand" => policy::git_push_text(&arg),
            other => panic!("unknown fn {other}"),
        };
        assert_eq!(got, expected, "{func}({arg:?})");
        checked += 1;
    }
    assert!(checked >= 90, "too few string cases replayed: {checked}");
}
