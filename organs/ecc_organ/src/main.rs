//! `ecc-organ` — CLI của cơ quan ECC trong Vivy-OPC.
//!
//! ```text
//! ecc-organ compile <ecc_root> <out_dir>          biên dịch .md → ecc_organ.vecc + slot DB#1
//! ecc-organ inspect <file.vecc>                   thống kê số (pod/division/kind/MCP)
//! ecc-organ verify  <file.vecc> <ecc_root>        kiểm trôi lệch tham chiếu .md (fail-closed)
//! ecc-organ route   <file.vecc> <ecc_root> [--pod N] [--k N] [--max-risk N] [--allow-mcp] [--show] <truy vấn...>
//! ecc-organ hook    <config-protection|doc-file-warning|git-push-reminder>   (stdin → stdout/stderr/exit)
//! ```

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use vivy_ecc_organ::catalog::{self, EntryKind};
use vivy_ecc_organ::classify::{Division, TaskPod};
use vivy_ecc_organ::hooks::HookId;
use vivy_ecc_organ::opc_bridge;
use vivy_ecc_organ::router::{RouteOptions, Router};
use vivy_ecc_organ::vecc::VeccImage;

const MAX_STDIN: usize = 1024 * 1024;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("compile") if args.len() == 3 => compile(Path::new(&args[1]), Path::new(&args[2])),
        Some("inspect") if args.len() == 2 => inspect(Path::new(&args[1])),
        Some("verify") if args.len() == 3 => verify(Path::new(&args[1]), Path::new(&args[2])),
        Some("route") if args.len() >= 4 => route(&args[1..]),
        Some("hook") if args.len() == 2 => return hook(&args[1]),
        _ => {
            eprintln!("usage: ecc-organ compile|inspect|verify|route|hook (xem đầu file main.rs)");
            return ExitCode::from(64);
        }
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("ecc-organ: {e}");
            ExitCode::FAILURE
        }
    }
}

fn compile(root: &Path, out_dir: &Path) -> io::Result<ExitCode> {
    let t0 = Instant::now();
    let entries = catalog::scan(root)?;
    let img = VeccImage::compile(&entries)?;
    let vecc_path = out_dir.join("ecc_organ.vecc");
    let n = img.write(&vecc_path)?;
    let vskills = opc_bridge::export_vskills(&img, false);
    std::fs::write(out_dir.join("ecc_vskills.opc72"), &vskills)?;
    let mut tools = Vec::new();
    for h in HookId::ALL {
        tools.extend_from_slice(&opc_bridge::hook_to_opc_tool(h, measure_p95_us(h)));
    }
    std::fs::write(out_dir.join("ecc_hooks.opc64"), &tools)?;
    println!(
        "vecc={} bytes={n} slots={} triggers={} mcp_pruned={} opc_vskills={} opc_tools={} ms={}",
        vecc_path.display(),
        img.slots.len(),
        img.triggers.len(),
        img.slots.iter().filter(|s| s.is_mcp_pruned()).count(),
        vskills.len() / opc_bridge::OPC_VSKILL_BYTES,
        HookId::ALL.len(),
        t0.elapsed().as_millis()
    );
    Ok(ExitCode::SUCCESS)
}

/// Đo p95 thật của hook trên payload mẫu (1.000 lần) để ghi vào `DirectToolSlot`.
fn measure_p95_us(h: HookId) -> u32 {
    let raw = match h {
        HookId::GitPushReminder => {
            r#"{"tool_name":"Bash","tool_input":{"command":"git push origin main"}}"#
        }
        _ => r#"{"tool_name":"Write","tool_input":{"file_path":"src/TODO.md"}}"#,
    };
    let mut ns: Vec<u128> = (0..1000)
        .map(|_| {
            let t = Instant::now();
            let _ = h.run(raw, false);
            t.elapsed().as_nanos()
        })
        .collect();
    ns.sort_unstable();
    u32::try_from(ns[949].div_ceil(1000))
        .unwrap_or(u32::MAX)
        .max(1)
}

fn inspect(path: &Path) -> io::Result<ExitCode> {
    let img = VeccImage::read(path)?;
    println!(
        "slots={} triggers={} strtab={} source_fnv={:016x}",
        img.slots.len(),
        img.triggers.len(),
        img.strtab.len(),
        img.source_fnv
    );
    for kind in [
        EntryKind::Skill,
        EntryKind::Agent,
        EntryKind::Command,
        EntryKind::Rule,
    ] {
        let n = img.slots.iter().filter(|s| s.kind == kind as u8).count();
        println!("kind.{}={n}", kind.code());
    }
    for pod in TaskPod::ALL {
        let n = img.slots.iter().filter(|s| s.task_pod == pod as u8).count();
        println!("{}={n}", pod.bundle_id());
    }
    for d in 1..=6u8 {
        let n = img.slots.iter().filter(|s| s.division == d).count();
        println!("{}={n}", Division::from_u8(d).code());
    }
    for r in 0..=3u8 {
        println!(
            "risk.R{r}={}",
            img.slots.iter().filter(|s| s.risk_tier == r).count()
        );
    }
    println!(
        "mcp_pruned={}",
        img.slots.iter().filter(|s| s.is_mcp_pruned()).count()
    );
    Ok(ExitCode::SUCCESS)
}

fn verify(path: &Path, root: &Path) -> io::Result<ExitCode> {
    let img = VeccImage::read(path)?;
    let bad = img.verify_md(root);
    for (id, why) in &bad {
        let s = img
            .slot(*id)
            .map(|s| img.md_path(s).to_string())
            .unwrap_or_default();
        println!("FAIL slot={id} reason={why} md={s}");
    }
    println!(
        "verified={} failed={}",
        img.slots.len() - bad.len(),
        bad.len()
    );
    Ok(if bad.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn route(args: &[String]) -> io::Result<ExitCode> {
    let img = VeccImage::read(Path::new(&args[0]))?;
    let root = PathBuf::from(&args[1]);
    let mut opts = RouteOptions::default();
    let mut show = false;
    let mut words = Vec::new();
    let mut it = args[2..].iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--allow-mcp" => opts.allow_mcp = true,
            "--show" => show = true,
            "--pod" => {
                opts.pod = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .and_then(TaskPod::from_u8)
            }
            "--k" => opts.top_k = it.next().and_then(|v| v.parse().ok()).unwrap_or(5),
            "--max-risk" => opts.max_risk = it.next().and_then(|v| v.parse().ok()).unwrap_or(3),
            w => words.push(w.to_string()),
        }
    }
    let router = Router::new(&img);
    let t = Instant::now();
    let hits = router.route(&words.join(" "), &opts);
    let us = t.elapsed().as_micros();
    for h in &hits {
        if let Some(s) = img.slot(h.slot_id) {
            println!(
                "slot={} score={} kind={} pod={} div={} risk=R{} md={}",
                h.slot_id,
                h.score,
                s.kind,
                s.task_pod,
                s.division,
                s.risk_tier,
                img.md_path(s)
            );
        }
    }
    println!("route_us={us}");
    if show {
        if let Some(h) = hits.first() {
            let md = router.load_md(&root, h.slot_id)?;
            println!("---\n{md}");
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn hook(name: &str) -> ExitCode {
    let Some(h) = HookId::from_code(name) else {
        eprintln!("unknown hook: {name}");
        return ExitCode::from(64);
    };
    let mut buf = Vec::new();
    let read = io::stdin().take(MAX_STDIN as u64 + 1).read_to_end(&mut buf);
    let truncated = read.is_err() || buf.len() > MAX_STDIN;
    buf.truncate(MAX_STDIN);
    let raw = String::from_utf8_lossy(&buf);
    let out = h.run(&raw, truncated);
    if !out.stderr.is_empty() {
        eprintln!("{}", out.stderr);
    }
    let _ = io::stdout().write_all(out.stdout.as_bytes());
    ExitCode::from(u8::try_from(out.exit_code).unwrap_or(1))
}
