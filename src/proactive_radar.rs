//! Proactive Intelligence Radar (`M4` — `ProactiveScout`).
//!
//! Scans authentic on-disk telemetry (never hardcoded or mocked) to emit prioritized,
//! evidence-backed proactive engineering suggestions:
//! 1. `memory/watchdog_reports/super_coder_arena_latest.json` (benchmark failures & Pass-2 recovery)
//! 2. `memory/dreaming_queue/dream_*.json` (recurring failure trajectories requiring distillation)
//! 3. `memory/coder_mission_ledger.json` & live `git status --porcelain` (dirty tree / stall risks)
//! 4. `vivy1_swarm::compute_live_host_clone_budget()` (`body_organs::capture_body_summary_c()`)

use crate::dsh_store::now_epoch_ms;
use crate::vivy1_swarm::{compute_live_host_clone_budget, CloneBudgetSnapshotC};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ProactivePriority {
    P0 = 0,
    P1 = 1,
    P2 = 2,
}

impl ProactivePriority {
    pub fn label(self) -> &'static str {
        match self {
            ProactivePriority::P0 => "P0",
            ProactivePriority::P1 => "P1",
            ProactivePriority::P2 => "P2",
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProactiveCategory {
    EarlyWarning = 0,
    ProactiveOptimization = 1,
    StrategicNextStep = 2,
}

impl ProactiveCategory {
    pub fn label(self) -> &'static str {
        match self {
            ProactiveCategory::EarlyWarning => "EarlyWarning",
            ProactiveCategory::ProactiveOptimization => "ProactiveOptimization",
            ProactiveCategory::StrategicNextStep => "StrategicNextStep",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProactiveSuggestion {
    pub id: String,
    pub priority: ProactivePriority,
    pub category: ProactiveCategory,
    pub title: String,
    pub evidence_path: String,
    pub metric_value: String,
    pub recommended_action: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProactiveRadarReport {
    pub generated_at_epoch_ms: i64,
    pub workspace_root: String,
    pub clone_budget: CloneBudgetSnapshotC,
    pub arena_pass_rate_pct: Option<f64>,
    pub dreaming_queue_count: usize,
    pub git_dirty_files: Option<usize>,
    pub suggestions: Vec<ProactiveSuggestion>,
}

fn probe_git_dirty_file_count(workspace_root: &Path) -> Option<usize> {
    if !workspace_root.join(".git").exists() {
        return None;
    }
    let out = Command::new("git")
        .arg("status")
        .arg("--porcelain")
        .current_dir(workspace_root)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let count = text.lines().filter(|l| !l.trim().is_empty()).count();
    Some(count)
}

/// Scan real on-disk telemetry in `workspace_root` and emit prioritized proactive suggestions.
pub fn scan_workspace_proactive_radar(workspace_root: &Path) -> ProactiveRadarReport {
    let mut suggestions: Vec<ProactiveSuggestion> = Vec::new();
    let clone_budget = compute_live_host_clone_budget();

    // 1. Super Coder Truth Arena report
    let arena_path = workspace_root.join("memory/watchdog_reports/super_coder_arena_latest.json");
    let mut arena_pass_rate_pct: Option<f64> = None;
    if arena_path.is_file() {
        if let Ok(raw) = fs::read_to_string(&arena_path) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                let total_tasks = val["summary"]["total_tasks"].as_u64().unwrap_or(0);
                let total_passed = val["summary"]["total_passed"].as_u64().unwrap_or(0);
                let p2_pct = val["summary"]["pass_at_2_8bit_replay_pct"].as_f64();
                arena_pass_rate_pct = p2_pct;

                if total_tasks > 0 && total_passed < total_tasks {
                    let failed_ids: Vec<String> = val["tasks"]
                        .as_array()
                        .map(|arr| {
                            arr.iter()
                                .filter(|t| t["final_status"].as_str() == Some("DREAMING_TRIGGERED"))
                                .filter_map(|t| t["task_id"].as_str().map(|s| s.to_string()))
                                .collect()
                        })
                        .unwrap_or_default();
                    let failed_preview = if failed_ids.is_empty() {
                        format!("{}/{} passed", total_passed, total_tasks)
                    } else {
                        failed_ids.join(", ")
                    };
                    suggestions.push(ProactiveSuggestion {
                        id: "SUG_ARENA_GAP".to_string(),
                        priority: ProactivePriority::P0,
                        category: ProactiveCategory::StrategicNextStep,
                        title: "Close Super Coder Arena Pass@2 gap via Multi-Turn Tool Loop"
                            .to_string(),
                        evidence_path: arena_path.to_string_lossy().replace('\\', "/"),
                        metric_value: format!(
                            "{}/{} PASS ({:.1}%), failed=[{}]",
                            total_passed,
                            total_tasks,
                            p2_pct.unwrap_or(0.0),
                            failed_preview
                        ),
                        recommended_action: "Route failing SWE-bench/Rust tasks through M2 run_vivy1_native_multi_turn_loop with iterative compiler/test feedback and Maker-Checker verification.".to_string(),
                    });
                }
            }
        }
    } else {
        suggestions.push(ProactiveSuggestion {
            id: "SUG_ARENA_MISSING".to_string(),
            priority: ProactivePriority::P1,
            category: ProactiveCategory::StrategicNextStep,
            title: "Run initial Super Coder Truth Arena baseline".to_string(),
            evidence_path: arena_path.to_string_lossy().replace('\\', "/"),
            metric_value: "missing".to_string(),
            recommended_action: "Execute `python arenas/sandbox_truth/run_vivy1_super_coder_arena.py --update-ledger` to establish a verified mechanical baseline.".to_string(),
        });
    }

    // 2. Dreaming Queue (`memory/dreaming_queue/dream_*.json`)
    let dreaming_dir = workspace_root.join("memory/dreaming_queue");
    let mut dreaming_labels: Vec<String> = Vec::new();
    if dreaming_dir.is_dir() {
        if let Ok(rd) = fs::read_dir(&dreaming_dir) {
            for ent in rd.flatten() {
                let p = ent.path();
                let is_dream = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("dream_") && n.ends_with(".json"))
                    .unwrap_or(false);
                if is_dream && p.is_file() {
                    let label = fs::read_to_string(&p)
                        .ok()
                        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                        .and_then(|v| v["task_label"].as_str().map(|s| s.to_string()))
                        .unwrap_or_else(|| {
                            p.file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("dream_unknown")
                                .to_string()
                        });
                    dreaming_labels.push(label);
                }
            }
        }
    }
    let dreaming_queue_count = dreaming_labels.len();
    if dreaming_queue_count > 0 {
        dreaming_labels.sort();
        let sample = dreaming_labels
            .iter()
            .take(4)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        suggestions.push(ProactiveSuggestion {
            id: "SUG_DREAMING_BACKLOG".to_string(),
            priority: ProactivePriority::P1,
            category: ProactiveCategory::EarlyWarning,
            title: "Distill queued Dreaming failure trajectories into FTS5 Playbooks".to_string(),
            evidence_path: dreaming_dir.to_string_lossy().replace('\\', "/"),
            metric_value: format!("{} queued dreaming records ({})", dreaming_queue_count, sample),
            recommended_action: "Inject dreaming_queue lessons via M3 build_native_memory_injection_block and verify Pass-1 recovery on re-run.".to_string(),
        });
    }

    // 3. Mission Ledger & Git Working Tree Hygiene
    let ledger_path = workspace_root.join("memory/coder_mission_ledger.json");
    if ledger_path.is_file() {
        if let Ok(raw) = fs::read_to_string(&ledger_path) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                let replays = val["replays_at_8bit"].as_u64().unwrap_or(0);
                let accepted = val["passes_accepted"].as_u64().unwrap_or(0);
                if replays > 0 && accepted > 0 && (replays * 100 / accepted.max(1)) >= 50 {
                    suggestions.push(ProactiveSuggestion {
                        id: "SUG_HIGH_REPLAY_RATIO".to_string(),
                        priority: ProactivePriority::P2,
                        category: ProactiveCategory::ProactiveOptimization,
                        title: "Reduce 8-bit Replay rate by pre-checking struct/API signatures"
                            .to_string(),
                        evidence_path: ledger_path.to_string_lossy().replace('\\', "/"),
                        metric_value: format!("replays_at_8bit={} vs passes_accepted={}", replays, accepted),
                        recommended_action: "Run targeted symbol lookup before editing Rust call sites to keep Pass-1 acceptance high at 2-bit speed.".to_string(),
                    });
                }
            }
        }
    }

    let git_dirty_files = probe_git_dirty_file_count(workspace_root);
    if let Some(dirty) = git_dirty_files {
        if dirty > 20 {
            suggestions.push(ProactiveSuggestion {
                id: "SUG_GIT_CHECKPOINT".to_string(),
                priority: ProactivePriority::P1,
                category: ProactiveCategory::EarlyWarning,
                title: "Create a clean Git checkpoint so cloned worktrees inherit latest verified code"
                    .to_string(),
                evidence_path: workspace_root.join(".git").to_string_lossy().replace('\\', "/"),
                metric_value: format!("{} dirty files in working tree", dirty),
                recommended_action: "Request human approval to commit verified milestones onto a clean branch so `git worktree add` clones include all latest modules.".to_string(),
            });
        }
    }

    // 4. Live Hardware Resource Governor -> Multi-Clone Utilization
    if clone_budget.effective_clone_cap >= 2 {
        suggestions.push(ProactiveSuggestion {
            id: "SUG_MULTI_CLONE_PARALLELISM".to_string(),
            priority: ProactivePriority::P2,
            category: ProactiveCategory::ProactiveOptimization,
            title: "Unlock parallel Self-Cloning Swarm execution for Arena & multi-file tasks"
                .to_string(),
            evidence_path: "body_organs::capture_body_summary_c()".to_string(),
            metric_value: format!(
                "available_ram={} MB, cores={}, safe_clone_cap={} (<=70% RAM, +1 human slot)",
                clone_budget.available_ram_mb,
                clone_budget.logical_cores,
                clone_budget.effective_clone_cap
            ),
            recommended_action: format!(
                "Dispatch up to {} concurrent Vivy-1 clones via vivy1_swarm::execute_self_cloning_swarm (Builder + IndependentVerifier) for linear throughput scaling.",
                clone_budget.effective_clone_cap
            ),
        });
    }

    suggestions.sort_by_key(|s| s.priority);

    ProactiveRadarReport {
        generated_at_epoch_ms: now_epoch_ms(),
        workspace_root: workspace_root.to_string_lossy().replace('\\', "/"),
        clone_budget,
        arena_pass_rate_pct,
        dreaming_queue_count,
        git_dirty_files,
        suggestions,
    }
}

/// Persist `ProactiveRadarReport` to `memory/watchdog_reports/proactive_radar_latest.{json,md}`.
pub fn write_proactive_radar_reports(
    workspace_root: &Path,
    report: &ProactiveRadarReport,
) -> Result<(PathBuf, PathBuf), String> {
    let reports_dir = workspace_root.join("memory/watchdog_reports");
    fs::create_dir_all(&reports_dir).map_err(|e| format!("RADAR_DIR_CREATE_ERROR: {}", e))?;

    let json_path = reports_dir.join("proactive_radar_latest.json");
    let md_path = reports_dir.join("proactive_radar_latest.md");

    let json_body = serde_json::to_string_pretty(report)
        .map_err(|e| format!("RADAR_JSON_SERIALIZE_ERROR: {}", e))?;
    fs::write(&json_path, json_body).map_err(|e| format!("RADAR_JSON_WRITE_ERROR: {}", e))?;

    let mut md = vec![
        format!(
            "# Vivy-1 Proactive Radar Report (`epoch_ms={}`)",
            report.generated_at_epoch_ms
        ),
        String::new(),
        format!(
            "- **Host Clone Capacity:** `{}` concurrent clones (`{} MB` free RAM, `{}` cores, `+1` human slot)",
            report.clone_budget.effective_clone_cap,
            report.clone_budget.available_ram_mb,
            report.clone_budget.logical_cores
        ),
        format!(
            "- **Arena Pass@2:** `{}` | **Dreaming Queue:** `{}` | **Git Dirty Files:** `{}`",
            report
                .arena_pass_rate_pct
                .map(|p| format!("{:.1}%", p))
                .unwrap_or_else(|| "N/A".to_string()),
            report.dreaming_queue_count,
            report
                .git_dirty_files
                .map(|n| n.to_string())
                .unwrap_or_else(|| "N/A".to_string())
        ),
        String::new(),
        "| Priority | Category | Suggestion | Evidence Metric | Recommended Action |".to_string(),
        "| :---: | :--- | :--- | :--- | :--- |".to_string(),
    ];

    for s in &report.suggestions {
        md.push(format!(
            "| `{}` | `{}` | **{}** | `{}` | {} |",
            s.priority.label(),
            s.category.label(),
            s.title,
            s.metric_value,
            s.recommended_action
        ));
    }
    md.push(String::new());

    fs::write(&md_path, md.join("\n")).map_err(|e| format!("RADAR_MD_WRITE_ERROR: {}", e))?;
    Ok((json_path, md_path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_proactive_radar_scans_synthetic_workspace_and_emits_prioritized_suggestions() {
        let tmp = std::env::temp_dir().join(format!("vivy_proactive_radar_test_{}", now_epoch_ms()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("memory/watchdog_reports")).unwrap();
        fs::create_dir_all(tmp.join("memory/dreaming_queue")).unwrap();

        let arena_json = json!({
            "summary": {
                "total_tasks": 4,
                "total_passed": 2,
                "pass_at_2_8bit_replay_pct": 50.0
            },
            "tasks": [
                {"task_id": "task_a", "final_status": "PASS_1_2BIT_ACCEPTED"},
                {"task_id": "task_b", "final_status": "DREAMING_TRIGGERED"}
            ]
        });
        fs::write(
            tmp.join("memory/watchdog_reports/super_coder_arena_latest.json"),
            arena_json.to_string(),
        )
        .unwrap();
        fs::write(
            tmp.join("memory/dreaming_queue/dream_arena_task_b.json"),
            json!({"task_label": "vivy_opc.arena.task_b"}).to_string(),
        )
        .unwrap();

        let report = scan_workspace_proactive_radar(&tmp);
        assert_eq!(report.arena_pass_rate_pct, Some(50.0));
        assert_eq!(report.dreaming_queue_count, 1);
        assert!(report.suggestions.len() >= 2);
        // Priority ordering P0 -> P1 -> P2
        assert_eq!(report.suggestions[0].priority, ProactivePriority::P0);
        assert_eq!(report.suggestions[0].id, "SUG_ARENA_GAP");
        assert!(report
            .suggestions
            .iter()
            .any(|s| s.id == "SUG_DREAMING_BACKLOG" && s.priority == ProactivePriority::P1));

        let (jp, mp) = write_proactive_radar_reports(&tmp, &report).unwrap();
        assert!(jp.is_file());
        assert!(mp.is_file());
        let md_text = fs::read_to_string(&mp).unwrap();
        assert!(md_text.contains("SUG_ARENA_GAP") || md_text.contains("Close Super Coder Arena"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_proactive_radar_scans_real_vivy_opc_workspace_and_writes_reports() {
        let ws_root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let report = scan_workspace_proactive_radar(ws_root);
        assert!(
            report.suggestions.len() >= 2,
            "real workspace scan must produce evidence-backed proactive suggestions"
        );
        assert!(report.clone_budget.effective_clone_cap >= 1);

        let (jp, mp) = write_proactive_radar_reports(ws_root, &report).unwrap();
        assert!(jp.is_file());
        assert!(mp.is_file());
    }
}
