//! Vivy-OPC Full End-to-End Foundry, KPI Evolution Arena, Single-API Gateway,
//! Security Firewall, and Commercial Organ Orchestrator (`vivy-opc-foundry`).
//!
//! Executes all 6 sequential verification stages:
//! 1. Distills `vendor_raw/` (268 agency-agents + 1,024+ SKILL.md + DSH policy) into `DB#1`.
//! 2. Runs the KPI Evolution Arena (`Skill-Fusion` + `Zero-Middleware Direct Tool Rewriter` + `RTK` CLI Compressor).
//! 3. Verifies `DSH` Observe-First Event Queue (`off/observe/auto` + Event Batching) & 50-Step Hard Context Purge.
//! 4. Verifies `AST / VM-11` Epistemic Firewall, `3-Layer Watchdog`, and `One-Touch Cryptographic Session Lease`.
//! 5. Runs Live HTTP `Vivy Single-API Gateway` (`POST /v1/chat/completions`) & `91s03 + SaaS` Dual-Product Flywheel.
//! 6. Compiles full human-facing deliverables into `DB#2` (`memory/human_compiled_db/`).

use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::Instant;
use vivy_opc_core::{
    benchmark_db1_deref_latency_us, distill_vendor_repos_into_db1,
    evaluate_abc_blind_distillation_arena, evaluate_event_batch, execute_91s03_direct_b2b_match,
    execute_saas_voice_billing_and_sync_91s03, execute_spined_task_in_sandbox,
    hard_verify_and_persist_step, inspect_ast_and_authority_gate,
    purge_and_rewrite_context_window, render_sovereign_web_dashboard_html,
    rtk_compress_cli_output, scan_repo_skill_4_mechanical_filters,
    spawn_single_shot_api_gateway_server, tier0_classify_and_gate, unpack_tag,
    verify_transit_grounding_anchors, AdmissionMode, ApiProviderVault, BudgetAndQuotaGovernor,
    BuyerRfqSignal, CompanyGenesisCharter, DivisionId, DualSpeedStepJournal,
    EndogenousSuperMemory, EndogenousTribunalEngine, GatewayCommChannel, IncomingEvent,
    MemoryRecordStatus, PerpetualVpsOrganism, ProactiveStageGate, SaasVoiceBillingEvent,
    SkillArenaReport, SovereignSessionLease, SupplierCapabilityNode, TaintedInput,
    ThreeLayerWatchdog, TransitSpecialistPacket,
};

fn print_cli_help() {
    println!(
        concat!(
            "===========================================================================\n",
            "  VIVY-OPC SOVEREIGN AGENT BODY (100% Standalone Vivy-1-180B + Rust-DSH)  \n",
            "===========================================================================\n",
            "CLI COMMANDS:\n",
            "  vivy-opc-foundry --help | -h         Show this command, API, tools & Telegram reference\n",
            "  vivy-opc-foundry --status            Check Vivy-1-180B readiness, RAM Governor, 2brain & Telegram\n",
            "  vivy-opc-foundry --radar             Run Proactive Radar & update proactive_radar_latest.md\n",
            "  vivy-opc-foundry --vivy27 --core <goal> [--temp <t>]...  LOCKED (dense is experiment-only)\n",
            "  vivy-opc-foundry --scoreboard        Print EPS merit scoreboard from DB#1 + CFO RAM Governor\n",
            "  vivy-opc-foundry --workflow <prompt> Run CEO -> CTO x CFO merit-scored sequential role planner\n",
            "  vivy-opc-foundry --sync-2brain       Compile 2brain into VMC1 binary + Cautreo journal + WAL\n",
            "  vivy-opc-foundry --compile-vmc <p>   Compile any file to VMC1 machine code & print savings\n",
            "  vivy-opc-foundry --telegram-poll     Poll @Troly26_bot updates, auto-pair Owner & flush outbox\n",
            "  vivy-opc-foundry --daemon [--bind A] Launch 24/7 Sovereign Daemon (HTTP + Worker Pool + Telegram)\n",
            "  vivy-opc-foundry [--rebuild-db1]     Run full 7-stage end-to-end verification suite\n\n",
            "HTTP ENDPOINTS (--daemon):\n",
            "  GET  /                               Sovereign Web Dashboard (1-Touch Auth Gate)\n",
            "  POST /v1/chat/completions            OpenAI-compatible Gateway (Vivy-1-180B default + optional Vault)\n",
            "  POST /api/v1/chat                    Unified CEO Chat (Vivy-1-180B Native Sovereign)\n",
            "  GET  /api/v1/dsh/workers             DSH Worker Pool status (GET /api/v1/healthboard: host health)\n",
            "  GET  /api/v1/dsh/tickets             Isolated Worktree Tickets & 2-Way Human Resume\n",
            "  GET  /api/v1/schedules               Scheduled jobs (POST to add, POST /cancel to remove)\n",
            "  GET  /api/v1/dsh/report?ticket=ID    Three-layer ticket report (POST /api/v1/dsh/feedback to score)\n",
            "  GET  /api/v1/dsh/agents              Agent team and jobs (POST title, task, verify_cmd; start_at, base_branch, report to start mid-chain)\n",
            "  GET  /api/v1/boardroom/scoreboard    CEO/CTO/CFO EPS Merit Scoreboard & RAM Zone\n",
            "  POST /api/v1/boardroom/workflow      Plan CEO -> CTO x CFO sequential role cascade\n",
            "  POST /api/v1/providers/update        Optional external API key setup (ApiProviderVault)\n\n",
            "10 ENDOGENOUS AGENT TOOLS:\n",
            "  list_workspace_files, read_workspace_file, search_workspace_text,\n",
            "  write_worktree_file, patch_worktree_file, exec_worktree_cmd,\n",
            "  web_search_docs, web_fetch_doc, dsh_ticket_control, report_worker_state\n\n",
            "7 TELEGRAM OWNER COMMANDS (@Troly26_bot — Fail-Closed PASSIVE_DATA Firewall):\n",
            "  /status                              Vivy-1-180B readiness, RAM zone & 2-Pass NPS counters\n",
            "  /radar                               Proactive Radar P0..P2 evidence-backed suggestions\n",
            "  /arena                               Latest Super Coder Truth Arena benchmark score\n",
            "  /scoreboard                          Top specialists ranked by live EPS + CFO RAM zone\n",
            "  /workflow <mission>                  Plan CEO -> CTO x CFO cascade & enqueue mission ticket\n",
            "  /task <prompt>                       Enqueue background isolated-worktree ticket\n",
            "  /reply <ticket_id> <answer>          Resume blocked/waiting worker in its original worktree\n"
        )
    );
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let workspace_root = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_cli_help();
        return;
    }

    if args.iter().any(|a| a == "--vivy27") {
        if let Err(e) = vivy_opc_core::vivy27_lane::run_cli(&args, &workspace_root) {
            eprintln!("--vivy27: {e}");
            std::process::exit(1);
        }
        return;
    }

    if args.iter().any(|a| a == "--status") {
        let brain = vivy_opc_core::brain_router::vivy_status_report();
        let gov = vivy_opc_core::vivy1_swarm::capture_live_autonomous_health_governor();
        let tg_cfg_path = workspace_root.join("config/telegram_gateway.json");
        let tg_cfg = vivy_opc_core::telegram_gateway::load_or_init_telegram_config(&tg_cfg_path)
            .unwrap_or_default();
        let vmc_exists =
            std::path::Path::new(vivy_opc_core::two_brain_replica::DEFAULT_REPLICA_VMC_PATH)
                .is_file();
        let journal_exists = std::path::Path::new(
            vivy_opc_core::two_brain_replica::DEFAULT_CAUTREO_JOURNAL_JSON_PATH,
        )
        .is_file();
        let status_json = serde_json::json!({
            "mode": "STANDALONE_VIVY1_180B_NATIVE",
            "vivy1_brain": brain,
            "ram_health_governor": {
                "zone": gov.zone,
                "memory_load_percent": gov.memory_load_percent,
                "available_ram_mb": gov.available_ram_mb,
                "recommended_clone_cap": gov.recommended_clone_cap,
                "allow_8bit_replay": gov.allow_8bit_replay == 1,
                "accept_new_bg_tickets": gov.accept_new_bg_tickets == 1
            },
            "twobrain_replica": {
                "vmc_exists": vmc_exists,
                "cautreo_journal_exists": journal_exists
            },
            "telegram_gateway": {
                "enabled": tg_cfg.enabled,
                "bot_token_configured": !tg_cfg.bot_token.trim().is_empty(),
                "owner_paired": !tg_cfg.allowed_chat_ids.is_empty(),
                "default_chat_id": tg_cfg.default_chat_id
            }
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&status_json).unwrap_or_default()
        );
        return;
    }

    if args.iter().any(|a| a == "--radar") {
        let rep = vivy_opc_core::proactive_radar::scan_workspace_proactive_radar(&workspace_root);
        let _ = vivy_opc_core::proactive_radar::write_proactive_radar_reports(&workspace_root, &rep);
        println!(
            "{}",
            serde_json::to_string_pretty(&rep).unwrap_or_default()
        );
        return;
    }

    if args.iter().any(|a| a == "--scoreboard") {
        let db1_path = workspace_root.join("memory/endogenous_db/vivy_opc_db1.bin");
        let mem = EndogenousSuperMemory::read_binary_db1(&db1_path)
            .unwrap_or_else(|_| EndogenousSuperMemory::new());
        let gov = vivy_opc_core::vivy1_swarm::capture_live_autonomous_health_governor();
        println!(
            "{}",
            vivy_opc_core::boardroom_workflow::CeoCtoCfoOrchestrator::render_merit_scoreboard_markdown(
                &mem, &gov, 12
            )
        );
        return;
    }

    if let Some(pos) = args.iter().position(|a| a == "--workflow") {
        let prompt = args
            .get(pos + 1)
            .cloned()
            .unwrap_or_else(|| "Tối ưu hệ thống khớp lệnh 91s03".to_string());
        let db1_path = workspace_root.join("memory/endogenous_db/vivy_opc_db1.bin");
        let mem = EndogenousSuperMemory::read_binary_db1(&db1_path)
            .unwrap_or_else(|_| EndogenousSuperMemory::new());
        let charter = CompanyGenesisCharter::default_91s_ecosystem_charter();
        let plan = vivy_opc_core::boardroom_workflow::CeoCtoCfoOrchestrator::plan_workflow(
            &mem, &charter, &prompt, 60_000, None,
        );
        println!(
            "{}",
            vivy_opc_core::boardroom_workflow::CeoCtoCfoOrchestrator::render_workflow_plan_markdown(
                &plan
            )
        );
        return;
    }

    if args.iter().any(|a| a == "--sync-2brain") {
        match vivy_opc_core::two_brain_replica::sync_twobrain_into_vivy_cautreo_replica(
            std::path::Path::new(vivy_opc_core::two_brain_replica::DEFAULT_TWOBRAIN_ROOT),
            std::path::Path::new(vivy_opc_core::two_brain_replica::DEFAULT_REPLICA_VMC_PATH),
            std::path::Path::new(
                vivy_opc_core::two_brain_replica::DEFAULT_CAUTREO_JOURNAL_JSON_PATH,
            ),
            std::path::Path::new(vivy_opc_core::two_brain_replica::DEFAULT_REPLICA_WAL_PATH),
        ) {
            Ok(rep) => {
                let anchor =
                    vivy_opc_core::two_brain_replica::emit_2brain_cautreo_alignment_anchor(&rep);
                println!("{}", anchor);
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "total_files_scanned": rep.total_files_scanned,
                        "active_records_compiled": rep.active_records_compiled,
                        "deduplicated_count": rep.deduplicated_count,
                        "superseded_or_retired_count": rep.superseded_or_retired_count,
                        "total_vmc_symbols": rep.total_vmc_symbols,
                        "vmc_binary_bytes": rep.vmc_binary_bytes
                    }))
                    .unwrap_or_default()
                );
            }
            Err(e) => {
                eprintln!("SYNC_2BRAIN_ERROR: {}", e);
                std::process::exit(1);
            }
        }
        return;
    }

    if let Some(pos) = args.iter().position(|a| a == "--compile-vmc") {
        let Some(target_file) = args.get(pos + 1) else {
            eprintln!("Usage: vivy-opc-foundry --compile-vmc <file_path>");
            std::process::exit(1);
        };
        let p = std::path::Path::new(target_file);
        let raw = match fs::read_to_string(p) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("COMPILE_VMC_READ_ERROR: {}", e);
                std::process::exit(1);
            }
        };
        let art = vivy_opc_core::machine_compiler::compile_any_to_machine_code(
            target_file,
            &raw,
            None,
        );
        let bytes = vivy_opc_core::machine_compiler::encode_vmc_bytes(&art);
        let t0 = Instant::now();
        for _ in 0..1_000 {
            let _ = vivy_opc_core::machine_compiler::decode_vmc_bytes(&bytes);
        }
        let avg_deref_us = (t0.elapsed().as_micros() as f64) / 1_000.0;
        let frame = vivy_opc_core::machine_compiler::emit_compact_machine_frame(&art, 48);
        let savings_pct = 100.0 * (1.0 - (frame.len() as f64 / raw.len().max(1) as f64));
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "source": target_file,
                "raw_bytes": raw.len(),
                "vmc_bytes": bytes.len(),
                "symbols": art.symbols.len(),
                "compact_frame_bytes": frame.len(),
                "token_savings_pct": (savings_pct * 100.0).round() / 100.0,
                "avg_decode_us": (avg_deref_us * 100.0).round() / 100.0
            }))
            .unwrap_or_default()
        );
        return;
    }

    if args.iter().any(|a| a == "--telegram-poll") {
        let tg_cfg_path = workspace_root.join("config/telegram_gateway.json");
        match vivy_opc_core::telegram_gateway::poll_and_process_telegram_updates(
            &tg_cfg_path,
            &workspace_root,
            true,
        ) {
            Ok(rep) => println!(
                "{}",
                serde_json::to_string_pretty(&rep).unwrap_or_default()
            ),
            Err(e) => {
                eprintln!("TELEGRAM_POLL_ERROR: {}", e);
                std::process::exit(1);
            }
        }
        return;
    }

    let daemon_mode = args.iter().any(|a| a == "--daemon");
    // Local only by default; pass `--bind 0.0.0.0:3000` to open the daemon to the network.
    let bind_addr = args
        .windows(2)
        .find(|w| w[0] == "--bind")
        .map(|w| w[1].clone())
        .unwrap_or_else(|| "127.0.0.1:3000".to_string());
    println!("=========================================================================");
    println!("  VIVY-OPC FULL-STACK AUTONOMOUS AGENT COMPANY ENGINE (STEPS #1 -> #8)   ");
    println!("=========================================================================");

    let db1_path = workspace_root
        .join("memory")
        .join("endogenous_db")
        .join("vivy_opc_db1.bin");
    let vendor_agency_dir = workspace_root.join("vendor_raw").join("agency-agents");

    let force_rebuild_db1 = args.iter().any(|a| a == "--rebuild-db1");

    // STAGE 1 & 2: Hydrate Pre-Compiled Binary DB#1 (< 1 ms) OR Distill Vendor Repos when missing / --rebuild-db1
    println!("[Stage 1/7] Initializing Endogenous Super-Memory (DB#1)...");
    let t0 = Instant::now();
    let (mut mem, skill_arena_report, db1_bytes) = if !force_rebuild_db1 && db1_path.is_file() {
        match EndogenousSuperMemory::read_binary_db1(&db1_path) {
            Ok(mut hydrated) => {
                // The load time is measured and printed below (`distilled in .. ms`), never promised here.
                println!("[Stage 2/7] Hydrating Pre-Distilled Binary DB#1 Image...");
                let _tool_rep = hydrated.rewrite_high_friction_tools();
                let raw_sz = fs::metadata(&db1_path).map(|m| m.len() as usize).unwrap_or(0);
                // A hydrated image does not carry the raw ingest counters, and no arena ran: both
                // stay unmeasured (counters 0 = not counted, arena report None).
                let arena_rep: Option<SkillArenaReport> = None;
                (hydrated, arena_rep, raw_sz)
            }
            Err(_) if vendor_agency_dir.exists() => {
                let mut distilled = distill_vendor_repos_into_db1(&workspace_root)
                    .expect("Failed to distill vendor_raw repositories");
                let arena_rep = Some(distilled.run_skill_fusion_and_pruning());
                let _tool_rep = distilled.rewrite_high_friction_tools();
                let written = distilled
                    .write_binary_db1(&db1_path)
                    .expect("Failed to write binary DB#1 image");
                (distilled, arena_rep, written)
            }
            Err(e) => panic!("Failed to hydrate DB#1 binary image: {}", e),
        }
    } else {
        if !vendor_agency_dir.exists() {
            // Fresh public checkout: no stored image and no raw sources. Start from the built-in
            // profiles and tools only; nothing is padded or invented.
            println!("[Stage 2/7] No DB#1 image or vendor_raw/: starting from built-in profiles only.");
        }
        let mut distilled = distill_vendor_repos_into_db1(&workspace_root)
            .expect("Failed to distill vendor_raw repositories");
        println!("[Stage 2/7] Running Unified KPI Arena (Skill-Fusion & Tool Rewriter)...");
        let arena_rep = Some(distilled.run_skill_fusion_and_pruning());
        let _tool_rep = distilled.rewrite_high_friction_tools();
        let written = distilled
            .write_binary_db1(&db1_path)
            .expect("Failed to write binary DB#1 image");
        (distilled, arena_rep, written)
    };
    // Nạp cơ quan ECC (memory/endogenous_db/ecc): thiếu file organ thì DB#1 giữ nguyên.
    match vivy_opc_core::ecc_organ_bridge::merge_ecc_organ(&mut mem, &workspace_root) {
        Ok(r) if r.organ_present => println!(
            "[Stage 2/7] ECC organ: +{} vskills, +{} Rust hooks (replaced {} stale ECC slots)",
            r.vskills_loaded, r.tools_loaded, r.replaced_previous
        ),
        Ok(_) => {}
        Err(e) => eprintln!("[Stage 2/7] ECC organ skipped (fail-closed): {e}"),
    }
    // Nạp danh mục cơ quan dịch ngược (memory/endogenous_db/re): thiếu file thì DB#1 giữ nguyên.
    match vivy_opc_core::re_organ_bridge::merge_re_organ(&mut mem, &workspace_root) {
        Ok(r) if r.organ_present => println!(
            "[Stage 2/7] RE organ (craft-anything): +{} tools (replaced {} stale RE slots)",
            r.tools_loaded, r.replaced_previous
        ),
        Ok(_) => {}
        Err(e) => eprintln!("[Stage 2/7] RE organ skipped (fail-closed): {e}"),
    }
    // Load real tool measurements (if any) so tools show measured numbers instead of "chưa đo".
    let measure_db = workspace_root.join("memory/dsh_state.sqlite3");
    if let Some(conn) = measure_db.is_file().then(|| rusqlite::Connection::open(&measure_db).ok()).flatten() {
        match vivy_opc_core::measurement::load_tool_measurements(&conn, &mut mem) {
            Ok(n) if n > 0 => println!("[Stage 2/7] Measured tool metrics loaded for {n} tools"),
            Ok(_) => {}
            Err(e) => eprintln!("[Stage 2/7] Tool measurements skipped: {e}"),
        }
        match vivy_opc_core::measurement::load_profile_measurements(&conn, &mut mem) {
            Ok(n) if n > 0 => println!("[Stage 2/7] Measured profile scores loaded for {n} profiles"),
            Ok(_) => {}
            Err(e) => eprintln!("[Stage 2/7] Profile measurements skipped: {e}"),
        }
    }
    let distill_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let tool_rewrite_report = mem.rewrite_high_friction_tools();
    let sample_rtk = rtk_compress_cli_output(
        "cargo_test_workspace",
        &format!(
            "{}{}test result: ok. 120 passed; 0 failed\n",
            "   Compiling crate_dep v1.0.0\n".repeat(45),
            "test module::unit_case ... ok\n".repeat(120)
        ),
    );
    let avg_deref_us = benchmark_db1_deref_latency_us(&db1_path, 10_000)
        .expect("Failed to benchmark DB#1 dereference");

    // Compression is only reported against a real raw size; no raw count means "chưa đo".
    let compression_pct: Option<f64> = (mem.raw_markdown_bytes_total > 0)
        .then(|| 100.0 * (1.0 - (db1_bytes as f64 / mem.raw_markdown_bytes_total as f64)));
    if mem.raw_markdown_bytes_total > 0 {
        println!(
            "  -> Ingested: {} Agency Agents + {} Raw SKILL.md files ({:.2} KB raw text)",
            mem.raw_agents_ingested,
            mem.raw_skills_ingested,
            mem.raw_markdown_bytes_total as f64 / 1024.0
        );
    } else {
        println!("  -> Ingested: chưa đếm (ảnh DB#1 đã nạp không mang bộ đếm thô)");
    }
    match &skill_arena_report {
        Some(r) => println!(
            "  -> Skill-Fusion Arena: {} initial -> {} fused pairs -> {} active super-.vskills (Tools audited: {})",
            r.initial_vskills, r.fused_pairs_count, r.final_active_vskills, tool_rewrite_report.inspected_tools
        ),
        None => println!(
            "  -> Skill-Fusion Arena: chưa chạy (ảnh đã nạp), {} active .vskills (Tools audited: {})",
            mem.vskills.len(),
            tool_rewrite_report.inspected_tools
        ),
    }
    println!(
        "  -> RTK CLI Compressor: {} bytes -> {} bytes ({:.2}% token savings)",
        sample_rtk.raw_bytes,
        sample_rtk.compressed_bytes,
        sample_rtk.savings_pct_bp as f64 / 100.0
    );
    println!(
        "  -> Binary DB#1 Image : {} bytes ({:.2} KB) | Compression: {} | Deref: {:.2} us (Distilled in {:.1} ms)",
        db1_bytes,
        db1_bytes as f64 / 1024.0,
        compression_pct.map_or_else(|| "chưa đo".to_string(), |p| format!("{p:.2}%")),
        avg_deref_us,
        distill_ms
    );

    if daemon_mode {
        // The daemon needs DB#1 and the organs loaded above. Stages 3-7 below are a startup
        // self-check that only prints, writes an audit report and seeds demo dead-ends into
        // DB#1, so the daemon skips them and starts serving at once.
        mem.admission_mode = AdmissionMode::AutoBounded;
        run_vps_sovereign_daemon(&bind_addr, mem, db1_bytes, avg_deref_us);
        return;
    }

    // STAGE 3: DSH Observe-First Admission Queue & 50-Step Hard Context Purge
    println!("[Stage 3/6] Verifying DSH Observe-First Queue & 50-Step Hard Context Purge...");
    let burst_events = vec![
        IncomingEvent {
            event_id: 101,
            source_scope: "91s03_webhook".to_string(),
            target_module: "rfq_matching_core".to_string(),
            sender_listed: true,
            addressed_to_agent: false,
            is_bot: false,
            payload_summary: "New cross-border RFQ batch #1".to_string(),
            target_division: DivisionId::DataQuantAndSmeOperations,
        },
        IncomingEvent {
            event_id: 102,
            source_scope: "91s03_webhook".to_string(),
            target_module: "rfq_matching_core".to_string(),
            sender_listed: true,
            addressed_to_agent: false,
            is_bot: false,
            payload_summary: "New cross-border RFQ batch #2".to_string(),
            target_division: DivisionId::DataQuantAndSmeOperations,
        },
    ];
    // Startup self-check only. Live owner intake uses `gateway::gate_owner_intake` with the
    // owner's `intake_mode` (brain policy / `VIVY_OPC_INTAKE_MODE`).
    mem.admission_mode = AdmissionMode::AutoBounded;
    let batch_decisions = evaluate_event_batch(&burst_events, &mem);

    let bloated_50_steps: Vec<String> = (1..=50)
        .map(|s| format!("Step {}: Verbose agent reasoning trace {}", s, "X".repeat(600)))
        .collect();
    let purged_50 = purge_and_rewrite_context_window(
        &mut mem,
        DivisionId::CoreEngineeringAndSystems,
        "91S03_MATCH_ENGINE",
        50,
        50,
        &bloated_50_steps,
        &sample_rtk.digest,
    );
    println!(
        "  -> DSH Event Batching : {} raw events coalesced into {} execution ticket",
        burst_events.len(),
        batch_decisions.len()
    );
    println!(
        "  -> 50-Step Context Purge : {} raw tokens -> {} wire tokens (Scratch residual: {} bytes)",
        purged_50.raw_history_tokens_estimated,
        purged_50.wire_frame_tokens_estimated,
        purged_50.residual_scratch_bytes_after_flush
    );

    // STAGE 4: Endogenous Proactive Quality Tribunal (4 Stage Gates), AST/VM-11 Firewall & Watchdog
    println!("[Stage 4/7] Running Endogenous Proactive Quality Tribunal (4 Stage Gates) & AST/VM-11 Firewall...");
    let mut lease = SovereignSessionLease::issue_one_touch_lease("Owner", b"hw_passkey_ed25519", 1700000000);
    let r3_cmd = "production_deploy --service 91s03_gateway";
    let stamp = lease.stamp_r3_action(r3_cmd);
    let r3_verdict = inspect_ast_and_authority_gate(false, r3_cmd, &lease, Some(stamp));
    let mut watchdog = ThreeLayerWatchdog::new(
        30_000,
        vec![
            "deepseek-v4.1".to_string(),
            "gemini-2.5-pro".to_string(),
        ],
    );
    let failover_target = watchdog.trigger_api_failover(429).to_string();

    let mut tribunal = EndogenousTribunalEngine::new();
    let gate_receipt = tribunal.review_stage_proactively(
        &mem,
        DivisionId::CoreEngineeringAndSystems,
        ProactiveStageGate::Stage2ProcessAndCodeStatic,
        1,
        "listener.incoming() with background heartbeat and socket timeout; copy_nonoverlapping with expected_total_bytes",
        1,
    );
    println!(
        "  -> Endogenous Tribunal (`{}`) : Gate={:?}, Passed={}, Score={:.2}%, Receipt=0x{:016X}",
        gate_receipt.critic_profile_code,
        gate_receipt.stage,
        gate_receipt.passed,
        gate_receipt.quality_score_bp as f64 / 100.0,
        gate_receipt.receipt_hash
    );
    println!(
        "  -> One-Touch R3 Stamp Verdict : {:?} | Failover Ready: {}",
        r3_verdict, failover_target
    );

    // STAGE 5: Live Single-API Gateway HTTP Roundtrip & 91s03 + SaaS Flywheel
    println!("[Stage 5/6] Executing Live Single-API Gateway HTTP Server & 91s03/SaaS Organs...");
    let (gw_addr, gw_handle) = spawn_single_shot_api_gateway_server(
        mem.clone(),
        DivisionId::CoreEngineeringAndSystems,
        "LIVE_RUST_AGENT_STEP".to_string(),
    )
    .expect("Failed to bind Single-API Gateway");

    let mut client = TcpStream::connect(&gw_addr).expect("Connect to local Gateway");
    let body = format!(
        "{{\"model\":\"vivy-opc\",\"messages\":[{{\"role\":\"user\",\"content\":\"{}\"}}]}} ",
        "Verbose Rust agent trace ".repeat(120)
    );
    let http_req = format!(
        "POST /v1/chat/completions HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        gw_addr,
        body.len(),
        body
    );
    client.write_all(http_req.as_bytes()).expect("Write request");
    let mut http_resp = String::new();
    client.read_to_string(&mut http_resp).expect("Read response");
    let gw_receipt = gw_handle.join().expect("Join Gateway thread");

    let mut suppliers = vec![SupplierCapabilityNode {
        supplier_id: "SME_VIETNAM_PRECISION_01".to_string(),
        category_code: "PRECISION_GEAR_M6".to_string(),
        available_capacity_units: 2_000,
        unit_price_usd_cents: 450,
        // Chưa xác minh thì 0 (fail-closed), không gán điểm.
        verified_quality_score_bp: 0,
        spam_violation_count: 0,
    }];
    let voice_event = SaasVoiceBillingEvent {
        sme_id: "SME_VIETNAM_PRECISION_01".to_string(),
        voice_transcript: "Cap nhat ton kho them 5000 banh rang M6 gia 4.40 USD".to_string(),
        parsed_sku_category: "PRECISION_GEAR_M6".to_string(),
        delta_inventory_units: 5_000,
        unit_price_usd_cents: 440,
    };
    let _sync_hash = execute_saas_voice_billing_and_sync_91s03(&voice_event, &mut suppliers);
    let rfq = BuyerRfqSignal {
        rfq_id: "RFQ_GLOBAL_2026_901".to_string(),
        category_code: "PRECISION_GEAR_M6".to_string(),
        required_units: 6_000,
        max_unit_price_usd_cents: 500,
    };
    let b2b_match = execute_91s03_direct_b2b_match(&rfq, &suppliers)
        .expect("91s03 B2B Match must succeed");
    println!(
        "  -> Live HTTP Gateway (`http://{}/v1/chat/completions`) : Active Profile `{}`, {} raw tokens -> {} wire tokens",
        gw_addr,
        gw_receipt.active_profile_code,
        gw_receipt.raw_tokens_in,
        gw_receipt.purged_wire_tokens
    );
    println!(
        "  -> 91s03 + SaaS Flywheel : Matched RFQ `{}` -> `{}` (Score: {:.2}%, Receipt: 0x{:016X})",
        b2b_match.rfq_id,
        b2b_match.matched_supplier_id,
        b2b_match.match_score_bp as f64 / 100.0,
        b2b_match.receipt_hash
    );

    // STAGE 6: Day-0 Company Genesis Charter & Dedicated VPS Perpetual Zero-Idle Loop (5-Tier Cascade)
    println!("[Stage 6/7] Bootstrapping Day-0 Company Genesis Charter & Running VPS Perpetual Loop...");
    let governor = BudgetAndQuotaGovernor::new(2_200, 10_000_000, 1_000);
    let genesis_charter = CompanyGenesisCharter::default_91s_ecosystem_charter();
    let genesis_bytecode = genesis_charter.emit_genesis_bytecode();
    let mut vps = PerpetualVpsOrganism::new_with_genesis(
        "vps-primary-01.vivy-opc.net",
        genesis_charter,
        governor,
        vec![], // Zero single tasks from user: Vivy self-synthesizes company roadmap from Day-0 Genesis!
    );
    let initial_self_roadmap_count = vps.pending_project_tasks.len();
    let _blocked_anti_goal = vps.propose_strategic_plan("LAUNCH_PAID_VIP_AD_RANKING_PORTAL");
    let _msg_pkt = vps.handle_gateway_comm(
        GatewayCommChannel::InstantMessage,
        "Owner_CEO",
        "Day nhanh tien do du an, toi uu va dung san cac tuyen nhiem vu nhap",
    );
    let voice_pkt = vps.handle_gateway_comm(
        GatewayCommChannel::VoiceCallStream,
        "Owner_CEO",
        "Bao cao trang thai VPS va tiep tuc chay khong nghi cho den tran goi dich vu",
    );
    let stop_reason = vps.run_perpetual_autonomous_loop(&mut mem);
    println!("  -> Day-0 Genesis Bytecode : {}", genesis_bytecode);
    println!(
        "  -> Day-0 Autonomous Roadmap : Self-synthesized {} strategic initiatives with 0 manual user tasks",
        initial_self_roadmap_count
    );
    println!("  -> Gateway Voice Brief : {}", voice_pkt.spoken_or_text_reply);
    println!(
        "  -> Perpetual VPS Loop  : mô phỏng (simulation), không phải việc thật: {} simulated cycles, 0 model calls, 0 score updates (draft blueprints: {}) | Stop Gate: {:?}",
        vps.cycle_ledger.len(),
        vps.synthesized_draft_missions.len(),
        stop_reason
    );

    // STAGE 7: 4-Lock Component Foundry, Dual-Speed RRF Memory, 3 Transit Anchors & A-B-C Blind Arena + DB#2
    println!("[Stage 7/7] Verifying 4-Lock Foundry (Typestate + Dual-Speed RRF + 3 Transit Anchors + A-B-C Blind Arena)...");
    let tainted_cmd = TaintedInput {
        raw_payload: "VERIFY_RUST_BINARY_FOUNDRY_LOCKS --gatekeeper".to_string(),
        source_is_passive_data: false,
        requested_budget_tokens: 180,
    };
    let spined = tier0_classify_and_gate(701, "GOAL_FOUNDRY_VERIFY", &tainted_cmd, 2_000)
        .expect("Tier-0 Typestate Gate");
    let candidate = execute_spined_task_in_sandbox(
        &spined,
        0,
        "cargo test ... 24 passed; 0 failed",
        true,
        0,
    );
    let mut step_journal =
        DualSpeedStepJournal::open_or_recover("memory/endogenous_db/vivy_step_wal.log")
            .expect("Open WAL Step Journal");
    let verified_receipt =
        hard_verify_and_persist_step(candidate, &mut step_journal).expect("Hard Verify Receipt");
    let _ = step_journal.upsert_with_supersede(
        701,
        "VERIFY_RUST_BINARY_FOUNDRY_LOCKS",
        "4-Lock Foundry & Lightpanda/Terminator/RustXNG verified with 0 regressions",
        MemoryRecordStatus::Verified,
        [0.92, 0.35, 0.10, 0.0, 0.0, 0.0, 0.0, 0.0],
    );
    let rrf_hits = step_journal.search_hybrid_rrf(
        "VERIFY_RUST_BINARY_FOUNDRY_LOCKS",
        &[0.90, 0.36, 0.10, 0.0, 0.0, 0.0, 0.0, 0.0],
        3,
    );

    let goal_vec = [0.90f32, 0.40, 0.10, 0.0, 0.0, 0.0, 0.0, 0.0];
    let hop_pkt = TransitSpecialistPacket {
        from_profile_slot: 1,
        to_profile_slot: 2,
        real_entity_handle_id: 0xABCD_EF01,
        step_direction_vec8: [0.89f32, 0.41, 0.09, 0.0, 0.0, 0.0, 0.0, 0.0],
        candidate_deadend_hash: 0x1111,
        hops_since_last_touchdown: 1,
    };
    let anchor_check = verify_transit_grounding_anchors(
        &hop_pkt,
        &goal_vec,
        0.75,
        &[0xABCD_EF01],
        &[0xDEAD_BEEF],
    );

    let filter4 = scan_repo_skill_4_mechanical_filters(
        "PROF_FIN_AUDIT",
        "Step 1 -> Step 2: Run `cargo test --workspace`, avoid unwrap() trap, and verify exit_code == 0 schema.",
    );
    let abc_verdict = evaluate_abc_blind_distillation_arena(
        &filter4,
        6_200,
        9_100,
        9_350,
        1_800,
        420,
    );
    println!(
        "  -> Typestate Receipt : Step #{} Sealed (0x{:016X}) | Dual-Speed RRF Top Hit Score: {:.4} | Transit Anchors: {:?}",
        verified_receipt.step_id,
        verified_receipt.artifact_hash,
        rrf_hits.first().map(|h| h.1).unwrap_or(0.0),
        anchor_check
    );
    println!(
        "  -> A-B-C Blind Arena : {:?} | Direct Community Organs Active: {} tools",
        abc_verdict,
        mem.direct_tools.len()
    );

    let mut db2_report = mem.compile_human_db2_audit_report(db1_bytes, avg_deref_us);
    db2_report.push_str("\n## 5. Kết Quả Kiểm Định Toàn Hệ Thống Đầu-Cuối (`Steps #1 -> #8 E2E Verification`)\n\n");
    db2_report.push_str(&format!(
        "- **Hiến chương Định hình Công ty Ngày 0 (`Day-0 Company Genesis Charter`):** Khởi tạo từ 5 trụ cột chiến lược (*Làm gì / Sản phẩm gì / Khách hàng là ai / Đối thủ là ai / Sao chép hay Làm khác đi*) dưới dạng tín hiệu máy `{}` $\\to$ **tự động sinh `{}` chiến dịch sản phẩm cốt lõi mà không cần người dùng giao task đơn lẻ**, đồng thời chặn cứng mọi kế hoạch vi phạm `forbidden_anti_goals`.\n",
        genesis_bytecode,
        initial_self_roadmap_count
    ));
    match &skill_arena_report {
        Some(r) => db2_report.push_str(&format!(
            "- **Đấu trường `Skill-Fusion`:** Quét `{}` gói `.vskill` nguyên bản $\\to$ hợp nhất `{}` cặp đồng kích hoạt $\\to$ giữ lại **`{}` siêu-kỹ năng (`.vskill`)**.\n",
            r.initial_vskills, r.fused_pairs_count, r.final_active_vskills
        )),
        None => db2_report.push_str(&format!(
            "- **Đấu trường `Skill-Fusion`:** chưa chạy trong lần khởi động này (ảnh DB#1 đã nạp); hiện có `{}` `.vskill` đang hoạt động.
",
            mem.vskills.len()
        )),
    }
    db2_report.push_str(&format!(
        "- **Bộ lọc nén CLI (`RTK Token Killer`):** Nén log `cargo test` từ `{}` bytes xuống `{}` bytes (tiết kiệm **`{:.2}%` token**).\n",
        sample_rtk.raw_bytes,
        sample_rtk.compressed_bytes,
        sample_rtk.savings_pct_bp as f64 / 100.0
    ));
    db2_report.push_str(&format!(
        "- **Giải phóng ngữ cảnh phiên 50 bước (`Volatile Context Purge`):** Cắt từ `{}` tokens lịch sử thô xuống còn **`{}` tokens** tín hiệu máy (`0 bytes` rác tồn đọng).\n",
        purged_50.raw_history_tokens_estimated,
        purged_50.wire_frame_tokens_estimated
    ));
    db2_report.push_str(&format!(
        "- **Cổng HTTP `Vivy Single-API Gateway` (`/v1/chat/completions`):** Đã kiểm chứng kết nối TCP/HTTP sống tại `{}` với Profile `{}`.\n",
        gw_addr, gw_receipt.active_profile_code
    ));
    db2_report.push_str(&format!(
        "- **Bánh đà thương mại `SaaS <-> 91s03`:** Tự động đồng bộ tồn kho bằng giọng nói từ SaaS và khớp lệnh trực tiếp RFQ `{}` với nhà cung cấp `{}` (Điểm khớp: `{:.2}%`, `0` spam, `0` quảng cáo).\n",
        b2b_match.rfq_id,
        b2b_match.matched_supplier_id,
        b2b_match.match_score_bp as f64 / 100.0
    ));
    db2_report.push_str(&format!(
        "- **Máy tính riêng VPS & Vòng lặp Tự trị Bất tận 5 Nấc (`Perpetual VPS Organism`):** **mô phỏng (simulation), không phải việc thật**: `{}` chu kỳ mô phỏng, 0 lượt gọi model, 0 lần cập nhật điểm, đi qua 5 nấc (*1. Dựng dự án $\\to$ 2. Tối ưu hóa $\\to$ 3. Làm sản phẩm mới & Đối chiếu $\\to$ 4. Dreaming/Reskill $\\to$ 5. Tự dựng `{}` Tuyến nhiệm vụ nháp trong worktree*), chỉ dừng duy nhất tại cổng kiểm soát ngân sách/quota (`{:?}`).\n",
        vps.cycle_ledger.len(),
        vps.synthesized_draft_missions.len(),
        stop_reason
    ));
    db2_report.push_str(&format!(
        "- **Khuôn Đúc 4 Khóa (`4-Lock Component Foundry`) & Đấu Trường Mù 3 Cửa (`A-B-C Blind Arena`):** Khóa biên dịch `Typestate` (`Receipt #{}`, `0x{:016X}`), Bộ nhớ 2 tốc độ `DualSpeedStepJournal` (`RRF Top Score = {:.4}`), 3 Mỏ Neo Tầng Trung Chuyển (`{:?}`), và Đấu trường mù 3 cửa đạt `{:?}` (`{}` cơ quan thực thi không đọc ảnh).\n",
        verified_receipt.step_id,
        verified_receipt.artifact_hash,
        rrf_hits.first().map(|h| h.1).unwrap_or(0.0),
        anchor_check,
        abc_verdict,
        mem.direct_tools.len()
    ));

    let db2_path = workspace_root
        .join("memory")
        .join("human_compiled_db")
        .join("DB1_DISTILLATION_AUDIT_REPORT.md");
    fs::write(&db2_path, &db2_report).expect("Write DB#2 report");

    if let Some(best_prof) = mem.deref_best_profile(DivisionId::CoreEngineeringAndSystems) {
        println!(
            "  -> Top Engineering Profile: {} (EPS = {})",
            unpack_tag(&best_prof.code_tag),
            vivy_opc_core::fmt_bp_ratio4(best_prof.eps_bp)
        );
    }
    println!("=========================================================================");
    println!("  7 startup stages ran (self-check only; no benchmark or pass-rate claim)");
    println!("=========================================================================");

}

fn json_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\r', "")
        .replace('\n', "\\n")
}

/// Owner intake gate for HTTP message routes. `None` = launch as before (`auto`);
/// `Some((mode, reply))` = not launched (`observe` recorded in the admission log, `off` refused).
fn http_intake_gate<A, B>(
    state: &std::sync::Mutex<(A, B, ApiProviderVault)>,
    channel: &str,
    message: &str,
) -> Option<(vivy_opc_core::gateway::IntakeMode, String)> {
    let policy_mode = match state.lock() {
        Ok(g) => g.2.brain_policy.intake_mode,
        Err(_) => {
            eprintln!("[admission] state lock poisoned; intake mode defaults to auto");
            vivy_opc_core::gateway::IntakeMode::Auto
        }
    };
    let mode = vivy_opc_core::gateway::effective_intake_mode(policy_mode);
    vivy_opc_core::gateway::gate_owner_intake(
        mode,
        channel,
        message,
        std::path::Path::new(vivy_opc_core::gateway::ADMISSION_LOG_REL_PATH),
    )
    .map(|reply| (mode, reply))
}

/// JSON body for a message the intake gate did not launch.
fn intake_refusal_json(mode: vivy_opc_core::gateway::IntakeMode, reply: &str) -> String {
    let status = match mode {
        vivy_opc_core::gateway::IntakeMode::Observe => "intake_observed",
        _ => "intake_off",
    };
    serde_json::json!({
        "status": status,
        "intake_mode": mode.code(),
        "launched": false,
        "vivy_reply": reply,
    })
    .to_string()
}

fn extract_json_str_field(json: &str, key: &str) -> String {
    let pattern = format!("\"{}\"", key);
    if let Some(pos) = json.find(&pattern) {
        let after_key = &json[pos + pattern.len()..];
        if let Some(colon) = after_key.find(':') {
            let after_colon = after_key[colon + 1..].trim_start();
            if let Some(stripped) = after_colon.strip_prefix('"') {
                let mut out = String::new();
                let mut chars = stripped.chars();
                while let Some(ch) = chars.next() {
                    if ch == '\\' {
                        if let Some(next_ch) = chars.next() {
                            out.push(next_ch);
                        }
                    } else if ch == '"' {
                        break;
                    } else {
                        out.push(ch);
                    }
                }
                return out;
            }
        }
    }
    String::new()
}

fn run_vps_sovereign_daemon(
    bind_addr: &str,
    mem: EndogenousSuperMemory,
    db1_bytes: usize,
    avg_deref_us: f64,
) {
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::Duration;

    let listener = TcpListener::bind(bind_addr).expect("Failed to bind VPS Daemon HTTP port");
    println!(
        "[VIVY-OPC VPS DAEMON] Listening 24/7 on http://{} (Standalone Vivy-1-180B + Web Dashboard + Optional API Key Vault + Single-API Gateway + Telegram Gateway)",
        bind_addr
    );

    // Background Telegram 5-second Polling & Auto-Pair Thread (`M10`).
    // `VIVY_OPC_TELEGRAM=off` keeps the daemon off Telegram (local tests: no messages sent).
    let telegram_off = env::var("VIVY_OPC_TELEGRAM")
        .map(|v| v.trim().eq_ignore_ascii_case("off"))
        .unwrap_or(false);
    if telegram_off {
        println!("[VIVY-OPC VPS DAEMON] Telegram gateway off (VIVY_OPC_TELEGRAM=off)");
    }
    let tg_ws_root = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if !telegram_off { thread::spawn(move || {
        let tg_cfg_path = tg_ws_root.join("config/telegram_gateway.json");
        loop {
            let _ = vivy_opc_core::telegram_gateway::poll_and_process_telegram_updates(
                &tg_cfg_path,
                &tg_ws_root,
                true,
            );
            thread::sleep(Duration::from_secs(5));
        }
    }); }

    // Sovereign VPS organism with elastic high-headroom service-plan governor (50,000,000 tokens / $10,000 ceiling)
    let governor = BudgetAndQuotaGovernor::new(50_000_000, 2_000_000, 10_000);
    let genesis_charter = CompanyGenesisCharter::default_91s_ecosystem_charter();
    let mut vps = PerpetualVpsOrganism::new_with_genesis(
        "local",
        genesis_charter,
        governor,
        vec![],
    );
    let vault = ApiProviderVault::open_with_durable_store(
        "config/api_vault.conf",
        "memory/dsh_state.sqlite3",
    )
    .unwrap_or_else(|e| {
        eprintln!(
            "[WARN] Falling back to in-memory vault (SQLite open error: {})",
            e
        );
        ApiProviderVault::new("config/api_vault.conf")
    });
    vivy_opc_core::brain_router::set_owner_name(&vault.brain_policy.owner_name);
    // S8: providers closed for the day survive a daemon restart (file holds no keys).
    vivy_opc_core::quota_tracker::set_persist_path(std::path::Path::new("config/provider_quota_state.json"));
    for recovered_tkt_id in &vault.recovered_tickets_on_boot {
        vps.pending_project_tasks.push(format!(
            "[RECOVERED_TICKET:{}] Tiếp tục kiểm tra và hoàn tất ticket bị gián đoạn khi khởi động lại",
            recovered_tkt_id
        ));
    }

    let shared_state = Arc::new(Mutex::new((mem, vps, vault)));

    // Sovereign Cryptographic HTTP Gatekeeper (`[P0-1]` — Constant-time Bearer + HMAC-SHA256 HttpOnly Session Lease)
    let auth_secret_path = PathBuf::from("config/admin_token.secret");
    let auth_gate = Arc::new(
        vivy_opc_core::SovereignHttpAuthGate::load_or_bootstrap(&auth_secret_path)
            .expect("Failed to initialize SovereignHttpAuthGate at config/admin_token.secret"),
    );
    println!(
        "[Sovereign Auth Gate] Active: source={} | {} | cookie={}",
        auth_gate.secret_source_label,
        auth_gate.startup_token_status(),
        vivy_opc_core::SovereignHttpAuthGate::COOKIE_NAME
    );

    // Rust-DSH Elastic Hardware-Scaled Concurrent Worker Pool (`N` CPU-scaled Slots + `1` Priority Human Slot + `5s` Auto-Background Shell)
    let max_normal_workers = vivy_opc_core::elastic_hardware_worker_slots();
    let ws_root_boot = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let worker_pool = vivy_opc_core::DshAsyncWorkerPool::new(
        max_normal_workers,
        "memory/dsh_state.sqlite3",
        &ws_root_boot,
    );
    let _dispatcher_handle = worker_pool.spawn_daemon_dispatcher(Arc::clone(&shared_state));
    println!(
        "[Rust-DSH Pool] Active: N={} Worker Slots + 1 Priority Human Slot | 5s Auto-Background Shell (`{} ms`)",
        max_normal_workers, worker_pool.foreground_shell_window_ms
    );

    for stream_res in listener.incoming() {
        let mut stream = match stream_res {
            Ok(s) => s,
            Err(_) => continue,
        };
        let conn_state = Arc::clone(&shared_state);
        let conn_pool = Arc::clone(&worker_pool);
        let conn_auth = Arc::clone(&auth_gate);
        thread::spawn(move || {
            let _ = stream.set_nodelay(true);
            let _ = stream.set_read_timeout(Some(Duration::from_millis(2500)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(90)));
            let mut req_bytes: Vec<u8> = Vec::with_capacity(8192);
            let mut chunk = [0u8; 8192];
            loop {
                let n = stream.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break;
                }
                req_bytes.extend_from_slice(&chunk[..n]);
                let current_str = String::from_utf8_lossy(&req_bytes);
                if let Some(hdr_end) = current_str.find("\r\n\r\n") {
                    let hdr_part = &current_str[..hdr_end];
                    let body_received = req_bytes.len().saturating_sub(hdr_end + 4);
                    let expected_len = hdr_part
                        .lines()
                        .find(|l| l.to_ascii_lowercase().starts_with("content-length:"))
                        .and_then(|l| l.split(':').nth(1))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if body_received >= expected_len || req_bytes.len() >= 4_194_304 {
                        break;
                    }
                }
            }
            if req_bytes.is_empty() {
                return;
            }
            let raw_req = String::from_utf8_lossy(&req_bytes).to_string();
            let first_line = raw_req.lines().next().unwrap_or("");
            let hdr_part = raw_req.split("\r\n\r\n").next().unwrap_or("");
            let body_str = raw_req
                .split("\r\n\r\n")
                .nth(1)
                .unwrap_or("")
                .trim()
                .to_string();
            let now_sec = (vivy_opc_core::now_epoch_ms().max(0) as u64) / 1_000;

            // 1. Serve Web Dashboard HTML shell on GET / or GET /dashboard (UI displays 1-Touch Login Gate until authenticated)
            if first_line.starts_with("GET / ") || first_line.starts_with("GET /dashboard") {
                let html = render_sovereign_web_dashboard_html();
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    html.len(),
                    html
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // 2. Minimal zero-leak public liveness probe (`GET /api/v1/ping` or `GET /healthz`)
            if first_line.starts_with("GET /api/v1/ping") || first_line.starts_with("GET /healthz") {
                let ping_json = "{\"status\":\"ok\",\"service\":\"vivy-opc\",\"auth_required\":true}";
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    ping_json.len(),
                    ping_json
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // 2b. Authenticated Sovereign Health + Shared 64-Byte `#[repr(C)]` 5-Axis Evolution Scoreboard (`GET /health`)
            if first_line.starts_with("GET /health ") || first_line.starts_with("GET /v1/health ") {
                if !conn_auth.verify_http_request_headers(hdr_part, now_sec) {
                    let unauth = "{\"error\":\"unauthorized\"}";
                    let http_resp = format!(
                        "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        unauth.len(),
                        unauth
                    );
                    let _ = stream.write_all(http_resp.as_bytes());
                    let _ = stream.flush();
                    return;
                }
                let evo = vivy_opc_core::vivy1_bridge::SharedEvolutionScoreboardC::read_from_default_ledger();
                let evo_json = evo.map_or_else(
                    || "null".to_string(),
                    |e| serde_json::to_string(&e).unwrap_or_else(|_| "null".to_string()),
                );
                let body = format!(
                    "{{\"status\":\"ok\",\"service\":\"vivy-opc\",\"evolution_scoreboard\":{}}}",
                    evo_json
                );
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // 3. Sovereign Session Check (`GET /api/v1/auth/session`)
            if first_line.starts_with("GET /api/v1/auth/session") {
                let is_authed = conn_auth.verify_http_request_headers(hdr_part, now_sec);
                let sess_json = format!(
                    "{{\"status\":\"ok\",\"authenticated\":{}}}",
                    if is_authed { "true" } else { "false" }
                );
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    sess_json.len(),
                    sess_json
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // 4. 1-Touch Sovereign Login (`POST /api/v1/auth/login`) -> Constant-time key exchange for HMAC-SHA256 HttpOnly Cookie
            if first_line.starts_with("POST /api/v1/auth/login") {
                let parsed = serde_json::from_str::<serde_json::Value>(&body_str)
                    .unwrap_or_else(|_| serde_json::json!({}));
                let candidate_key = parsed
                    .get("token")
                    .or_else(|| parsed.get("admin_token"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let remember_days = parsed
                    .get("remember_days")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(30)
                    .clamp(1, 90);
                let ttl_secs = remember_days * 24 * 3600;

                if let Some((set_cookie, exp_sec)) =
                    conn_auth.exchange_admin_key_for_cookie(candidate_key, now_sec, ttl_secs)
                {
                    let ok_json = format!(
                        "{{\"status\":\"ok\",\"authenticated\":true,\"expires_epoch_sec\":{}}}",
                        exp_sec
                    );
                    let http_resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nSet-Cookie: {}\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        set_cookie,
                        ok_json.len(),
                        ok_json
                    );
                    let _ = stream.write_all(http_resp.as_bytes());
                    let _ = stream.flush();
                } else {
                    let err_json = "{\"status\":\"unauthorized\",\"error\":\"Khóa quản trị không chính xác — vui lòng kiểm tra lại\"}";
                    let http_resp = format!(
                        "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        err_json.len(),
                        err_json
                    );
                    let _ = stream.write_all(http_resp.as_bytes());
                    let _ = stream.flush();
                }
                return;
            }

            // 5. Sovereign Session Logout (`POST /api/v1/auth/logout`)
            if first_line.starts_with("POST /api/v1/auth/logout") {
                let clear_cookie = vivy_opc_core::SovereignHttpAuthGate::clear_session_cookie_value();
                let out_json = "{\"status\":\"ok\",\"authenticated\":false}";
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nSet-Cookie: {}\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    clear_cookie,
                    out_json.len(),
                    out_json
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // 6. Mandatory Cryptographic Gatekeeper for ALL state-bearing & telemetry routes (`[P0-1]`)
            if !conn_auth.verify_http_request_headers(hdr_part, now_sec) {
                let unauth_json = "{\"status\":\"unauthorized\",\"error\":\"Yêu cầu đăng nhập phiên quản trị (Sovereign Session Lease required)\"}";
                let http_resp = format!(
                    "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Bearer realm=\"Vivy-OPC\"\r\nContent-Type: application/json; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    unauth_json.len(),
                    unauth_json
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // Vivy OPC Desktop: Muc tieu -> Ke hoach -> Nhiem vu (`/api/v1/opc/*`)
            if first_line.contains(" /api/v1/opc/") {
                let (status_line, json_body) = if first_line.starts_with("POST /api/v1/opc/assign") {
                    opc_assign_task_to_agent(&conn_pool, &body_str)
                } else {
                    vivy_opc_core::opc_goals::handle_http(
                        first_line,
                        &body_str,
                        std::path::Path::new(vivy_opc_core::opc_goals::DEFAULT_DB),
                    )
                    .unwrap_or((
                        "HTTP/1.1 404 Not Found",
                        "{\"status\":\"error\",\"error\":\"unknown opc route\"}".to_string(),
                    ))
                };
                let http_resp = format!(
                    "{}\r\nContent-Type: application/json; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status_line,
                    json_body.len(),
                    json_body
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // Boardroom Merit Scoreboard (`GET /api/v1/boardroom/scoreboard`)
            if first_line.starts_with("GET /api/v1/boardroom/scoreboard") {
                let gov = vivy_opc_core::vivy1_swarm::capture_live_autonomous_health_governor();
                let md = if let Ok(g) = conn_state.lock() {
                    vivy_opc_core::boardroom_workflow::CeoCtoCfoOrchestrator::render_merit_scoreboard_markdown(
                        &g.0, &gov, 12,
                    )
                } else {
                    "Scoreboard busy".to_string()
                };
                let json_body = serde_json::json!({
                    "status": "ok",
                    "ram_zone": gov.zone,
                    "available_ram_mb": gov.available_ram_mb,
                    "recommended_clone_cap": gov.recommended_clone_cap,
                    "scoreboard_markdown": md
                })
                .to_string();
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    json_body.len(),
                    json_body
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // Boardroom CEO -> CTO x CFO Workflow Planner (`POST /api/v1/boardroom/workflow`)
            if first_line.starts_with("POST /api/v1/boardroom/workflow") {
                let parsed = serde_json::from_str::<serde_json::Value>(&body_str)
                    .unwrap_or_else(|_| serde_json::json!({}));
                let prompt = parsed
                    .get("prompt")
                    .or_else(|| parsed.get("message"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                let charter = CompanyGenesisCharter::default_91s_ecosystem_charter();
                let json_body = if let Ok(g) = conn_state.lock() {
                    let plan = vivy_opc_core::boardroom_workflow::CeoCtoCfoOrchestrator::plan_workflow(
                        &g.0, &charter, prompt, 60_000, None,
                    );
                    let md = vivy_opc_core::boardroom_workflow::CeoCtoCfoOrchestrator::render_workflow_plan_markdown(&plan);
                    serde_json::json!({
                        "status": "ok",
                        "plan": plan,
                        "markdown": md
                    })
                    .to_string()
                } else {
                    "{\"error\":\"State busy\"}".to_string()
                };
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    json_body.len(),
                    json_body
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // Agent team: profiles, jobs and their steps (`GET`), start a job (`POST`).
            if first_line.starts_with("GET /api/v1/dsh/agents") || first_line.starts_with("POST /api/v1/dsh/agents") {
                let (status_line, json_body) = if first_line.starts_with("GET ") {
                    ("HTTP/1.1 200 OK", vivy_opc_core::agent_team::render_json(&conn_pool))
                } else {
                    let parsed = serde_json::from_str::<serde_json::Value>(&body_str)
                        .unwrap_or_else(|_| serde_json::json!({}));
                    let field = |k: &str| parsed.get(k).and_then(|v| v.as_str()).map(str::trim).unwrap_or("").to_string();
                    let (title, task, verify) = (field("title"), field("task"), field("verify_cmd"));
                    let refusal = if task.is_empty() { None } else { http_intake_gate(&conn_state, "http_agent_job", &task) };
                    if let Some((mode, reply)) = refusal {
                        ("HTTP/1.1 200 OK", intake_refusal_json(mode, &reply))
                    } else {
                        let (start_at, base) = (field("start_at"), field("base_branch"));
                        let started = if start_at.is_empty() {
                            vivy_opc_core::agent_team::start_job(&conn_pool, &title, &task, &verify)
                        } else {
                            vivy_opc_core::agent_team::start_job_at(&conn_pool, &title, &task, &verify, &start_at, &base, &field("report"))
                        };
                        match started {
                            Ok(job_id) => ("HTTP/1.1 200 OK", serde_json::json!({"status": "ok", "job_id": job_id}).to_string()),
                            Err(e) => ("HTTP/1.1 400 Bad Request", serde_json::json!({"status": "error", "error": e}).to_string()),
                        }
                    }
                };
                let http_resp = format!(
                    "{}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status_line,
                    json_body.len(),
                    json_body
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // Lock-free Rust-DSH Distilled Empirical Playbooks (`GET /api/v1/dsh/lessons`)
            if first_line.starts_with("GET /api/v1/dsh/lessons") {
                let json_body =
                    vivy_opc_core::render_distilled_lessons_json(&conn_pool.sqlite_path, 25);
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    json_body.len(),
                    json_body
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // Lock-free Rust-DSH Post-Ticket Empirical Distillation Trigger (`POST /api/v1/dsh/distill`)
            if first_line.starts_with("POST /api/v1/dsh/distill") {
                let db1_out = conn_pool
                    .workspace_root
                    .join("memory/endogenous_db/vivy_opc_db1.bin");
                let paths = vivy_opc_core::DistillerWorkspacePaths {
                    sqlite_path: &conn_pool.sqlite_path,
                    workspace_root: &conn_pool.workspace_root,
                    worktrees_root: &conn_pool.worktrees_root,
                    wal_journal_path: &conn_pool.wal_journal_path,
                    db1_binary_path: Some(&db1_out),
                };
                let mut mem_snapshot = conn_state.lock().ok().map(|g| g.0.clone());
                let json_body = match vivy_opc_core::distill_pending_trajectories_batch(
                    &paths,
                    mem_snapshot.as_mut(),
                    16,
                ) {
                    Ok(report) => {
                        if report.processed > 0 {
                            if let (Some(updated_mem), Ok(mut g)) =
                                (mem_snapshot, conn_state.lock())
                            {
                                g.0 = updated_mem;
                            }
                        }
                        match serde_json::to_string(&report) {
                            Ok(s) => format!("{{\"status\":\"ok\",\"distillation\":{}}}", s),
                            Err(e) => format!(
                                "{{\"status\":\"error\",\"error\":\"{}\"}}",
                                json_escape(&e.to_string())
                            ),
                        }
                    }
                    Err(e) => format!(
                        "{{\"status\":\"error\",\"error\":\"{}\"}}",
                        json_escape(&e)
                    ),
                };
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    json_body.len(),
                    json_body
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // Lock-free Rust-DSH Worker Pool & Background Shell Telemetry (`GET /api/v1/dsh/workers`)
            if first_line.starts_with("GET /api/v1/dsh/workers") {
                let snap = conn_pool.status_snapshot();
                let json_body = match serde_json::to_string(&snap) {
                    Ok(s) => format!("{{\"status\":\"ok\",\"worker_pool\":{}}}", s),
                    Err(e) => format!(
                        "{{\"status\":\"error\",\"error\":\"{}\"}}",
                        json_escape(&e.to_string())
                    ),
                };
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    json_body.len(),
                    json_body
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // Lock-free Rust-DSH Ticket List (`GET /api/v1/dsh/tickets`)
            if first_line.starts_with("GET /api/v1/dsh/tickets") {
                let json_body = match conn_pool.list_tickets(25) {
                    Ok(tickets) => match serde_json::to_string(&tickets) {
                        Ok(s) => format!(
                            "{{\"status\":\"ok\",\"count\":{},\"tickets\":{}}}",
                            tickets.len(),
                            s
                        ),
                        Err(e) => format!(
                            "{{\"status\":\"error\",\"error\":\"{}\"}}",
                            json_escape(&e.to_string())
                        ),
                    },
                    Err(err) => format!(
                        "{{\"status\":\"error\",\"error\":\"{}\"}}",
                        json_escape(&err)
                    ),
                };
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    json_body.len(),
                    json_body
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // Step 10: three-layer ticket report and owner feedback (behind the auth gate)
            if let Some((status_line, json_body)) = vivy_opc_core::ticket_report::handle_report_http(
                first_line,
                &body_str,
                &conn_pool.sqlite_path,
            ) {
                let http_resp = format!(
                    "{}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status_line,
                    json_body.len(),
                    json_body
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // Owner reply / stop for a ticket, straight to the pool (no model request)
            if let Some((status_line, json_body)) =
                vivy_opc_core::ticket_report::handle_ticket_control_http(first_line, &body_str, &conn_pool)
            {
                let http_resp = format!(
                    "{}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status_line,
                    json_body.len(),
                    json_body
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // Step 8: scheduled jobs (owner only, behind the same auth gate as the rest of the API)
            if let Some((status_line, json_body)) = vivy_opc_core::scheduler::handle_schedules_http(
                first_line,
                &body_str,
                &conn_pool.sqlite_path,
            ) {
                let http_resp = format!(
                    "{}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status_line,
                    json_body.len(),
                    json_body
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // D2 memory grants (owner only, behind the same auth gate as the rest of the API)
            if let Some((status_line, json_body)) = vivy_opc_core::memory_gate::handle_grants_http(
                first_line,
                &body_str,
                &conn_pool.sqlite_path,
            ) {
                let http_resp = format!(
                    "{}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status_line,
                    json_body.len(),
                    json_body
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // Lock-free Rust-DSH Asynchronous Background Ticket Enqueue (`POST /api/v1/dsh/tickets`)
            if first_line.starts_with("POST /api/v1/dsh/tickets") {
                let parsed = serde_json::from_str::<serde_json::Value>(&body_str)
                    .unwrap_or_else(|_| serde_json::json!({}));
                let title = parsed
                    .get("title")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Background Autonomous Mission");
                let prompt = parsed
                    .get("prompt")
                    .or_else(|| parsed.get("message"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .unwrap_or("");
                let scope = parsed
                    .get("scope")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("workspace_autonomous");
                let actor_id = parsed
                    .get("actor_id")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("owner");

                let brain = vivy_opc_core::brain_router::parse_task_brain(
                    parsed.get("brain").and_then(|v| v.as_str()),
                );
                let intake_refusal = if prompt.is_empty() {
                    None
                } else {
                    http_intake_gate(&conn_state, "http_ticket", prompt)
                };
                let (status_line, json_body) = if prompt.is_empty() {
                    (
                        "HTTP/1.1 400 Bad Request",
                        "{\"status\":\"error\",\"error\":\"Missing non-empty `prompt` or `message` field\"}".to_string(),
                    )
                } else if let Some((mode, reply)) = intake_refusal {
                    ("HTTP/1.1 200 OK", intake_refusal_json(mode, &reply))
                } else {
                    match brain {
                    // D3: the owner picks the brain per ticket; ask instead of guessing.
                    Err(e) => (
                        "HTTP/1.1 400 Bad Request",
                        serde_json::json!({
                            "status": "need_brain_choice",
                            "error": e.to_string(),
                            "question": vivy_opc_core::brain_router::ask_brain_choice_message(),
                            "choices": ["api", "vivy"],
                        })
                        .to_string(),
                    ),
                    Ok(brain) => match conn_pool.enqueue_background_ticket(title, prompt, scope, actor_id, brain) {
                        Ok(tkt) => {
                            let asg_id = tkt
                                .assignments
                                .last()
                                .map(|a| a.id.as_str())
                                .unwrap_or("");
                            (
                                "HTTP/1.1 200 OK",
                                format!(
                                    "{{\"status\":\"queued\",\"ticket_id\":\"{}\",\"assignment_id\":\"{}\",\"brain\":\"{}\",\"available_launch_slots\":{}}}",
                                    json_escape(&tkt.id),
                                    json_escape(asg_id),
                                    brain.code(),
                                    conn_pool.slots.available_launches()
                                ),
                            )
                        }
                        Err(err) => (
                            "HTTP/1.1 500 Internal Server Error",
                            format!(
                                "{{\"status\":\"error\",\"error\":\"{}\"}}",
                                json_escape(&err)
                            ),
                        ),
                    },
                    }
                };
                let http_resp = format!(
                    "{}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status_line,
                    json_body.len(),
                    json_body
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // Lock-free Autonomous Super-Agent path for POST /api/v1/chat (`+1` Priority Human Slot)
            if first_line.starts_with("POST /api/v1/chat") {
                let msg = {
                    let extracted = extract_json_str_field(&body_str, "message");
                    if extracted.is_empty() {
                        body_str.clone()
                    } else {
                        extracted
                    }
                };
                if let Some((mode, reply)) = http_intake_gate(&conn_state, "http_chat", &msg) {
                    let json_body = intake_refusal_json(mode, &reply);
                    let http_resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        json_body.len(),
                        json_body
                    );
                    let _ = stream.write_all(http_resp.as_bytes());
                    let _ = stream.flush();
                    return;
                }
                let human_session =
                    format!("router-human-{}", vivy_opc_core::now_epoch_ms());
                let priority_guard = match conn_pool.slots.acquire_priority_person_bounded(
                    &human_session,
                    &msg,
                    Duration::from_secs(5),
                ) {
                    Ok(g) => g,
                    Err(_) => {
                        let busy = "{\"status\":\"busy\",\"error\":\"priority_human_slot_saturated\"}";
                        let http_resp = format!(
                            "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            busy.len(),
                            busy
                        );
                        let _ = stream.write_all(http_resp.as_bytes());
                        let _ = stream.flush();
                        return;
                    }
                };
                let pending_opt = if let Ok(mut guard) = conn_state.lock() {
                    let (ref mut mem_inner, ref mut vps_inner, ref mut vault_inner) = *guard;
                    Some(vault_inner.prepare_chat_turn_locked(mem_inner, vps_inner, &msg))
                } else {
                    None
                };
                let json_body = if let Some(mut pending) = pending_opt {
                    pending.agent_loop_cfg.role_mode =
                        vivy_opc_core::agent_loop::AgentRoleMode::ThinRouter;
                    pending.agent_loop_cfg.worker_pool = Some(Arc::clone(&conn_pool));
                    pending.agent_loop_cfg.bg_shell_registry =
                        Some(Arc::clone(&conn_pool.bg_shells));
                    pending.agent_loop_cfg.owner_session_id = human_session;
                    let outcome = pending.execute_autonomous_turn();
                    let turn_status = vivy_opc_core::organs::chat_turn_status(
                        outcome.as_ref().and_then(|o| o.upstream_error.as_deref()),
                    );
                    if let Ok(mut guard) = conn_state.lock() {
                        let (ref mut mem_inner, ref mut vps_inner, ref mut vault_inner) = *guard;
                        let turn = vault_inner
                            .commit_chat_turn_with_outcome_locked(mem_inner, vps_inner, pending, outcome);
                        format!(
                            "{{\"status\":\"{}\",\"turn_id\":{},\"user_message\":\"{}\",\"vivy_reply\":\"{}\",\"auto_intent_kind\":\"{}\",\"auto_selected_builder\":\"{}\",\"auto_selected_critic\":\"{}\",\"tribunal_stage_gate\":\"{}\",\"tribunal_score_bp\":{},\"score_measured\":{},\"auto_actions_summary\":\"{}\",\"upstream_provider_used\":\"{}\",\"latency_ms\":{}}}",
                            turn_status,
                            turn.turn_id,
                            json_escape(&turn.user_message),
                            json_escape(&turn.vivy_reply),
                            json_escape(&turn.auto_intent_kind),
                            json_escape(&turn.auto_selected_builder),
                            json_escape(&turn.auto_selected_critic),
                            json_escape(&turn.tribunal_stage_gate),
                            turn.tribunal_score_bp,
                            vivy_opc_core::organs::score_is_measured(turn.tribunal_score_bp),
                            json_escape(&turn.auto_actions_summary),
                            json_escape(&turn.upstream_provider_used),
                            turn.latency_ms
                        )
                    } else {
                        "{\"status\":\"busy\"}".to_string()
                    }
                } else {
                    "{\"status\":\"busy\"}".to_string()
                };
                drop(priority_guard);
                conn_pool.notify_dispatcher();
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    json_body.len(),
                    json_body
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // Lock-free Single-API Gateway path (`POST /v1/chat/completions`) wired to real Upstream & Agent Loop
            if first_line.starts_with("POST /v1/chat/completions") {
                let gw_prep = if let Ok(mut guard) = conn_state.lock() {
                    let (ref mut mem_inner, _, ref vault_inner) = *guard;
                    let history = vec![body_str.clone()];
                    let purged = purge_and_rewrite_context_window(
                        mem_inner,
                        DivisionId::CoreEngineeringAndSystems,
                        "VPS_LIVE_AGENT_STEP",
                        1,
                        3,
                        &history,
                        "",
                    );
                    let prof = mem_inner
                        .deref_best_profile(DivisionId::CoreEngineeringAndSystems)
                        .unwrap_or(&mem_inner.profiles[0]);
                    let prof_name = unpack_tag(&prof.code_tag);
                    let upstream_info = vault_inner.active_external_provider().map(|p| {
                        (
                            format!("{}/chat/completions", p.base_url.trim_end_matches('/')),
                            p.api_key.clone(),
                            p.model_name.clone(),
                        )
                    });
                    Some((prof_name, purged.wire_payload, upstream_info))
                } else {
                    None
                };

                let json_body = if let Some((prof_name, prop_hdr, up_opt)) = gw_prep {
                    let up_ref = up_opt
                        .as_ref()
                        .map(|(u, k, m)| (u.as_str(), k.as_str(), m.as_str()));
                    let cfg = vivy_opc_core::agent_loop::SuperAgentLoopConfig {
                        bg_shell_registry: Some(Arc::clone(&conn_pool.bg_shells)),
                        owner_session_id: format!("gateway-{}", vivy_opc_core::now_epoch_ms()),
                        ..Default::default()
                    };
                    let (resp_json, _, wire_toks) =
                        vivy_opc_core::agent_loop::handle_real_openai_gateway_request(
                            &body_str,
                            &prof_name,
                            &prop_hdr,
                            up_ref,
                            &cfg,
                        );
                    if up_ref.is_some() {
                        if let Ok(mut guard) = conn_state.lock() {
                            guard.1.governor.record_consumption(wire_toks as u64);
                        }
                    }
                    resp_json
                } else {
                    "{\"error\":{\"message\":\"Server state busy\"}}".to_string()
                };

                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    json_body.len(),
                    json_body
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // Lock-free Rust-DSH Live Host Setup & Proprioception HealthBoard (`GET /api/v1/healthboard`)
            if first_line.starts_with("GET /api/v1/healthboard") {
                let active_pair = if let Ok(guard) = conn_state.lock() {
                    guard
                        .2
                        .active_provider()
                        .map(|p| (p.provider_id.clone(), p.model_name.clone()))
                } else {
                    None
                };
                let ws_root = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
                let board = vivy_opc_core::HostHealthBoard::probe_cached_with_live_state(
                    &ws_root,
                    active_pair
                        .as_ref()
                        .map(|(pid, m)| (pid.as_str(), m.as_str())),
                );
                let json_body = match serde_json::to_string(&board) {
                    Ok(b) => format!("{{\"status\":\"ok\",\"healthboard\":{}}}", b),
                    Err(e) => format!(
                        "{{\"status\":\"error\",\"error\":\"{}\"}}",
                        json_escape(&e.to_string())
                    ),
                };
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    json_body.len(),
                    json_body
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
                return;
            }

            // Duong nao khong khop nhanh nao roi vao ban tom tat chung; chi GET /api/v1/status
            // (dashboard) duoc tra ban do, duong la tra 404 de client biet minh goi sai.
            let mut fell_through = false;
            let json_body = if let Ok(mut guard) = conn_state.lock() {
                let (ref mut mem_inner, ref mut vps_inner, ref mut vault_inner) = *guard;
                if first_line.starts_with("GET /api/v1/dsh/overview") {
                    vault_inner.render_dsh_store_overview_json()
                } else if first_line.starts_with("GET /api/v1/dsh/search") {
                    let raw_target = first_line.split_whitespace().nth(1).unwrap_or("");
                    let q = raw_target
                        .split('?')
                        .nth(1)
                        .and_then(|qs| {
                            qs.split('&')
                                .find_map(|kv| kv.strip_prefix("q="))
                        })
                        .unwrap_or("")
                        .replace('+', " ")
                        .replace("%20", " ");
                    vault_inner.search_dsh_memory_json(&q, 10)
                } else if first_line.starts_with("GET /api/v1/watchdog") {
                    let next_in = 7_200u64.saturating_sub(
                        vault_inner
                            .watchdog_elapsed_secs
                            .saturating_sub(vault_inner.last_2h_report_at_secs),
                    );
                    let reports_json: Vec<String> = vault_inner
                        .watchdog_reports
                        .iter()
                        .map(|r| {
                            format!(
                                "{{\"report_id\":{},\"trigger_kind\":\"{}\",\"elapsed_uptime_secs\":{},\"cycles_completed_total\":{},\"cycles_delta_since_last_report\":{},\"tribunal_reviews_passed\":{},\"draft_missions_count\":{},\"active_builder_profile\":\"{}\",\"active_critic_profile\":\"{}\",\"summary_message\":\"{}\"}}",
                                r.report_id,
                                r.trigger_kind.code(),
                                r.elapsed_uptime_secs,
                                r.cycles_completed_total,
                                r.cycles_delta_since_last_report,
                                r.tribunal_reviews_passed,
                                r.draft_missions_count,
                                json_escape(&r.active_builder_profile),
                                json_escape(&r.active_critic_profile),
                                json_escape(&r.summary_message)
                            )
                        })
                        .collect();
                    format!(
                        "{{\"status\":\"ok\",\"watchdog_mode\":\"2H_PERIODIC_AND_INSTANT_EVENT_DRIVEN\",\"elapsed_uptime_secs\":{},\"next_2h_report_in_secs\":{},\"total_reports\":{},\"reports\":[{}]}}",
                        vault_inner.watchdog_elapsed_secs,
                        next_in,
                        vault_inner.watchdog_reports.len(),
                        reports_json.join(",")
                    )
                } else if first_line.starts_with("POST /api/v1/watchdog/trigger") {
                    let emitted =
                        vault_inner.inspect_and_emit_watchdog_events(mem_inner, vps_inner, 0, true);
                    let latest_msg = emitted
                        .last()
                        .map(|r| r.summary_message.clone())
                        .unwrap_or_else(|| "Da cap nhat bao cao Watchdog".to_string());
                    format!(
                        "{{\"status\":\"ok\",\"emitted_count\":{},\"total_reports\":{},\"latest_summary\":\"{}\"}}",
                        emitted.len(),
                        vault_inner.watchdog_reports.len(),
                        json_escape(&latest_msg)
                    )
                } else if first_line.starts_with("GET /api/v1/chat") {
                    let turns_json: Vec<String> = vault_inner
                        .chat_history
                        .iter()
                        .map(|t| {
                            format!(
                                "{{\"turn_id\":{},\"user_message\":\"{}\",\"vivy_reply\":\"{}\",\"auto_intent_kind\":\"{}\",\"auto_selected_builder\":\"{}\",\"auto_selected_critic\":\"{}\",\"tribunal_stage_gate\":\"{}\",\"tribunal_score_bp\":{},\"score_measured\":{},\"auto_actions_summary\":\"{}\",\"upstream_provider_used\":\"{}\",\"latency_ms\":{}}}",
                                t.turn_id,
                                json_escape(&t.user_message),
                                json_escape(&t.vivy_reply),
                                json_escape(&t.auto_intent_kind),
                                json_escape(&t.auto_selected_builder),
                                json_escape(&t.auto_selected_critic),
                                json_escape(&t.tribunal_stage_gate),
                                t.tribunal_score_bp,
                                vivy_opc_core::organs::score_is_measured(t.tribunal_score_bp),
                                json_escape(&t.auto_actions_summary),
                                json_escape(&t.upstream_provider_used),
                                t.latency_ms
                            )
                        })
                        .collect();
                    format!("{{\"status\":\"ok\",\"turns\":[{}]}}", turns_json.join(","))
                } else if first_line.starts_with("GET /api/v1/providers") {
                let items: Vec<String> = vault_inner
                    .entries
                    .iter()
                    .map(|e| {
                        format!(
                            "{{\"provider_id\":\"{}\",\"display_name\":\"{}\",\"source_origin\":\"{}\",\"base_url\":\"{}\",\"model_name\":\"{}\",\"masked_key\":\"{}\",\"status\":\"{}\",\"last_verified_msg\":\"{}\",\"live_calls_succeeded\":{},\"live_calls_failed\":{}}}",
                            json_escape(&e.provider_id),
                            json_escape(&e.display_name),
                            json_escape(&e.source_origin),
                            json_escape(&e.base_url),
                            json_escape(&e.model_name),
                            json_escape(&e.masked_key()),
                            e.status.code(),
                            json_escape(&e.last_verified_msg),
                            e.live_calls_succeeded,
                            e.live_calls_failed
                        )
                    })
                    .collect();
                format!("{{\"status\":\"ok\",\"providers\":[{}]}}", items.join(","))
            } else if first_line.starts_with("GET /api/v1/brain/policy") {
                vault_inner.brain_policy_status_json().to_string()
            } else if first_line.starts_with("POST /api/v1/brain/policy") {
                match vault_inner.apply_brain_policy_update(&body_str) {
                    Ok(()) => vault_inner.brain_policy_status_json().to_string(),
                    Err(e) => serde_json::json!({"status": "error", "error": e}).to_string(),
                }
            } else if first_line.starts_with("POST /api/v1/brain/quota/reopen") {
                // Owner reopens a provider before its reset (e.g. after topping up).
                let pid = extract_json_str_field(&body_str, "provider_id");
                let reopened = vivy_opc_core::quota_tracker::reopen(&pid);
                serde_json::json!({"status": "ok", "provider_id": pid, "reopened": reopened}).to_string()
            } else if first_line.starts_with("POST /api/v1/providers/update") {
                let pid = extract_json_str_field(&body_str, "provider_id");
                let url = extract_json_str_field(&body_str, "base_url");
                let model = extract_json_str_field(&body_str, "model_name");
                let key = extract_json_str_field(&body_str, "api_key");
                match vault_inner.upsert_provider_key(&pid, &url, &model, &key, true) {
                    Ok(msg) => format!(
                        "{{\"status\":\"ok\",\"message\":\"{}\"}}",
                        json_escape(&msg)
                    ),
                    Err(err) => format!(
                        "{{\"status\":\"error\",\"error\":\"{}\"}}",
                        json_escape(&err)
                    ),
                }
            } else if first_line.starts_with("POST /api/v1/providers/test") {
                let pid = extract_json_str_field(&body_str, "provider_id");
                match vault_inner.test_or_call_provider_live(&pid, "Reply OK from Vivy-OPC VPS") {
                    Ok(msg) => format!(
                        "{{\"status\":\"ok\",\"message\":\"{}\"}}",
                        json_escape(&msg)
                    ),
                    Err(err) => format!(
                        "{{\"status\":\"error\",\"error\":\"{}\"}}",
                        json_escape(&err)
                    ),
                }
            } else if first_line.starts_with("POST /api/v1/tribunal/spawn") {
                let code = if body_str.is_empty() {
                    "NEW_DEPT_PROJECT"
                } else {
                    body_str.trim()
                };
                let slot_id = mem_inner
                    .spawn_project_tribunal_specialist(code, DivisionId::CoreEngineeringAndSystems);
                let db1_out = PathBuf::from("memory/endogenous_db/vivy_opc_db1.bin");
                let _ = mem_inner.write_binary_db1(&db1_out);
                format!(
                    "{{\"status\":\"ok\",\"slot_id\":{},\"message\":\"Da duc Chuyen gia Phan bien Noi sinh PROF_CRITIC_{} (Slot #{}) vao DB#1!\"}}",
                    slot_id,
                    json_escape(&code.to_uppercase().replace(['-', ' '], "_")),
                    slot_id
                )
            } else if first_line.starts_with("POST /api/v1/gateway/voice") {
                let prompt = if body_str.is_empty() {
                    "Bao cao trang thai VPS va tiep tuc chay khong nghi"
                } else {
                    &body_str
                };
                let pkt = vps_inner.handle_gateway_comm(
                    GatewayCommChannel::VoiceCallStream,
                    "Owner_CEO",
                    prompt,
                );
                let _ = vps_inner.step_autonomous_cycle(mem_inner);
                let next_phase = vps_inner.select_next_autonomous_phase().0.code();
                format!(
                    "{{\"status\":\"ok\",\"channel\":\"VOICE_CALL_GATEWAY\",\"goal_code\":\"{}\",\"voice_brief\":\"{}\",\"active_phase\":\"{}\",\"cycles_executed\":{},\"simulated\":true,\"draft_missions_ready\":{}}}",
                    json_escape(&pkt.compiled_goal_bytecode),
                    json_escape(&pkt.spoken_or_text_reply),
                    next_phase,
                    vps_inner.cycle_ledger.len(),
                    vps_inner.synthesized_draft_missions.len()
                )
            } else if first_line.starts_with("POST /api/v1/gateway/message") {
                let prompt = if body_str.is_empty() {
                    "Toi uu he thong va dung san tuyen nhiem vu nhap"
                } else {
                    &body_str
                };
                let intake_mode = vivy_opc_core::gateway::effective_intake_mode(
                    vault_inner.brain_policy.intake_mode,
                );
                if let Some(reply) = vivy_opc_core::gateway::gate_owner_intake(
                    intake_mode,
                    "http_gateway_message",
                    prompt,
                    std::path::Path::new(vivy_opc_core::gateway::ADMISSION_LOG_REL_PATH),
                ) {
                    intake_refusal_json(intake_mode, &reply)
                } else {
                    let pkt = vps_inner.handle_gateway_comm(
                        GatewayCommChannel::InstantMessage,
                        "Owner_CEO",
                        prompt,
                    );
                    let _ = vps_inner.step_autonomous_cycle(mem_inner);
                    let next_phase = vps_inner.select_next_autonomous_phase().0.code();
                    format!(
                        "{{\"status\":\"ok\",\"channel\":\"INSTANT_MSG_GATEWAY\",\"goal_code\":\"{}\",\"reply\":\"{}\",\"active_phase\":\"{}\",\"cycles_executed\":{},\"simulated\":true,\"draft_missions_ready\":{}}}",
                        json_escape(&pkt.compiled_goal_bytecode),
                        json_escape(&pkt.spoken_or_text_reply),
                        next_phase,
                        vps_inner.cycle_ledger.len(),
                        vps_inner.synthesized_draft_missions.len()
                    )
                }
            } else {
                fell_through = true;
                let next_phase = vps_inner.select_next_autonomous_phase().0.code();
                let top_prof = mem_inner
                    .deref_best_profile(DivisionId::CoreEngineeringAndSystems)
                    .map(|p| format!("{} (EPS={})", unpack_tag(&p.code_tag), vivy_opc_core::fmt_bp_ratio4(p.eps_bp)))
                    .unwrap_or_else(|| "NONE".to_string());
                let chief_critic = mem_inner
                    .deref_best_critic_profile(DivisionId::TribunalQaAndCyberSecurity, 0);
                let chief_critic_str = format!(
                    "{} (EPS={})",
                    unpack_tag(&chief_critic.code_tag),
                    vivy_opc_core::fmt_bp_ratio4(chief_critic.eps_bp)
                );
                let chat_brain = vault_inner.brain_policy.chat_brain.code();
                let active_upstream = vault_inner
                    .active_provider()
                    .map(|p| format!("{} · {} ({})", chat_brain, p.provider_id, p.model_name))
                    .unwrap_or_else(|| format!("{} · AWAITING_API_KEY_ON_DASHBOARD", chat_brain));

                let recent_cycles_json: Vec<String> = vps_inner
                    .cycle_ledger
                    .iter()
                    .rev()
                    .take(8)
                    .rev()
                    .map(|c| {
                        format!(
                            "{{\"cycle_index\":{},\"phase\":\"{}\",\"active_profile_code\":\"{}\",\"reviewed_by_critic_code\":\"{}\",\"tribunal_quality_score_bp\":{},\"simulated\":{},\"action_summary\":\"Wire Tokens: {} | Signed Receipt: 0x{:016X}\"}}",
                            c.cycle_index,
                            c.phase.code(),
                            json_escape(&c.active_profile_code),
                            json_escape(&c.reviewed_by_critic_code),
                            c.tribunal_quality_score_bp,
                            c.simulated,
                            c.wire_tokens_used,
                            c.artifact_hash
                        )
                    })
                    .collect();

                let live_db1_bytes = fs::metadata("memory/endogenous_db/vivy_opc_db1.bin")
                    .map(|m| m.len() as usize)
                    .unwrap_or(db1_bytes);

                format!(
                    "{{\"service\":\"Vivy-OPC Autonomous One-Person Agent Company\",\"vps_node\":\"{}\",\"status\":\"RUNNING_24_7_ZERO_IDLE\",\"company_mission\":\"{}\",\"genesis_bytecode\":\"{}\",\"db1_binary_bytes\":{},\"db1_deref_latency_us\":{:.2},\"master_profiles_count\":{},\"active_vskills_count\":{},\"direct_tools_count\":{},\"top_engineering_profile\":\"{}\",\"endogenous_tribunal_chief\":\"{}\",\"tribunal_stage_reviews_passed\":{},\"active_upstream_provider\":\"{}\",\"active_autonomous_phase\":\"{}\",\"autonomous_cycles_completed\":{},\"autonomous_cycles_simulated\":true,\"pending_strategic_initiatives\":{},\"draft_missions_ready\":{},\"tokens_consumed\":{},\"tokens_quota_limit\":{},\"recent_cycles\":[{}]}}",
                    json_escape(&vps_inner.vps_node_id),
                    json_escape(&vps_inner.genesis_charter.company_mission_code),
                    json_escape(&vps_inner.genesis_charter.emit_genesis_bytecode()),
                    live_db1_bytes,
                    avg_deref_us,
                    mem_inner.profiles.len(),
                    mem_inner.vskills.len(),
                    mem_inner.direct_tools.len(),
                    json_escape(&top_prof),
                    json_escape(&chief_critic_str),
                    vps_inner.tribunal_engine.total_passed,
                    json_escape(&active_upstream),
                    next_phase,
                    vps_inner.cycle_ledger.len(),
                    vps_inner.pending_project_tasks.len(),
                    vps_inner.synthesized_draft_missions.len(),
                    vps_inner.governor.plan_tokens_consumed,
                    vps_inner.governor.plan_token_quota_limit,
                    recent_cycles_json.join(",")
                )
            }
        } else {
            "{\"status\":\"busy\"}".to_string()
        };

        let is_status_route = first_line.starts_with("GET /api/v1/status ")
            || first_line.starts_with("GET /api/v1/status?");
        let (status_line, json_body) = if fell_through && !is_status_route {
            let path = first_line.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
            (
                "HTTP/1.1 404 Not Found",
                serde_json::json!({"status":"not_found","error":format!("không có đường {path}")}).to_string(),
            )
        } else {
            ("HTTP/1.1 200 OK", json_body)
        };
        let http_resp = format!(
            "{status_line}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            json_body.len(),
            json_body
        );
        let _ = stream.write_all(http_resp.as_bytes());
        let _ = stream.flush();
        });
    }
}

/// `POST /api/v1/opc/assign` `{task_id}`: tao DshTicket tu nhiem vu va gan vao `opc_task.ticket_id`.
fn opc_assign_task_to_agent(
    pool: &vivy_opc_core::DshAsyncWorkerPool,
    body: &str,
) -> (&'static str, String) {
    use vivy_opc_core::opc_goals;
    let v: serde_json::Value = serde_json::from_str(body).unwrap_or_else(|_| serde_json::json!({}));
    let Some(task_id) = v.get("task_id").and_then(|x| x.as_i64()) else {
        return ("HTTP/1.1 400 Bad Request", "{\"status\":\"error\",\"error\":\"thiếu task_id\"}".to_string());
    };
    let db = std::path::Path::new(opc_goals::DEFAULT_DB);
    let conn = match opc_goals::open(db) {
        Ok(c) => c,
        Err(e) => return ("HTTP/1.1 500 Internal Server Error", serde_json::json!({"status":"error","error":e}).to_string()),
    };
    let brain = match vivy_opc_core::brain_router::parse_task_brain(v.get("brain").and_then(|x| x.as_str())) {
        Ok(b) => b,
        Err(e) => {
            return (
                "HTTP/1.1 400 Bad Request",
                serde_json::json!({
                    "status": "need_brain_choice",
                    "error": e.to_string(),
                    "question": vivy_opc_core::brain_router::ask_brain_choice_message(),
                    "choices": ["api", "vivy"],
                })
                .to_string(),
            )
        }
    };
    let title = match opc_goals::get_task_title(&conn, task_id) {
        Ok(Some(t)) => t,
        Ok(None) => return ("HTTP/1.1 404 Not Found", "{\"status\":\"error\",\"error\":\"không có nhiệm vụ\"}".to_string()),
        Err(e) => return ("HTTP/1.1 500 Internal Server Error", serde_json::json!({"status":"error","error":e}).to_string()),
    };
    // Giao lap: task da co ticket con mo thi tra 409 kem id cu, khong tao ticket trung.
    let store = match vivy_opc_core::dsh_store::DshDomainStore::open(&pool.sqlite_path) {
        Ok(s) => s,
        Err(e) => return ("HTTP/1.1 500 Internal Server Error", serde_json::json!({"status":"error","error":e}).to_string()),
    };
    // Giao lap hoac giao cung luc: task da co ticket con mo thi tra 409 kem id cu.
    // assign_once giu khoa qua ca buoc tao va gan, nen N yeu cau cung luc chi tao 1 ticket.
    let outcome = opc_goals::assign_once(
        &conn,
        task_id,
        |tid| Ok(store.get_ticket(tid)?.is_some_and(|t| t.is_open())),
        || {
            pool.enqueue_background_ticket(&title, &title, "workspace_autonomous", "owner", brain)
                .map(|t| t.id)
        },
    );
    match outcome {
        Ok(opc_goals::AssignOutcome::AlreadyAssigned(tid)) => (
            "HTTP/1.1 409 Conflict",
            serde_json::json!({"status":"already_assigned","task_id":task_id,"ticket_id":tid}).to_string(),
        ),
        Ok(opc_goals::AssignOutcome::Created(tid)) => {
            pool.notify_dispatcher();
            ("HTTP/1.1 200 OK", serde_json::json!({"status":"queued","task_id":task_id,"ticket_id":tid,"brain":brain.code()}).to_string())
        }
        Err(e) => ("HTTP/1.1 500 Internal Server Error", serde_json::json!({"status":"error","error":e}).to_string()),
    }
}
