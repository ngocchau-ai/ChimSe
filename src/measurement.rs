//! Measured-value table (step 1 of `MEASUREMENT_SOURCE_DESIGN.md`).
//!
//! A value is only reported once it has enough samples; before that it reads as
//! [`Measured::Unmeasured`]. Nothing here invents a number.

use rusqlite::{params, Connection};

/// Fewest samples before a value counts as measured (proposed default, owner may change it).
pub const MIN_SAMPLES: u32 = 5;

/// Result of reading one measurement key.
#[derive(Debug, Clone, PartialEq)]
pub enum Measured {
    /// Not enough samples yet (or never recorded).
    Unmeasured,
    /// Running mean over `samples` observations.
    Value { mean: f64, samples: u32, unit: String, source: String },
}

/// Raw observations kept per key (most recent), used for percentiles.
pub const RAW_KEEP: i64 = 200;

/// Create the tables if they are missing.
pub fn ensure_table(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS dsh_measurement (
            key TEXT PRIMARY KEY,
            sum REAL NOT NULL,
            samples INTEGER NOT NULL,
            unit TEXT NOT NULL,
            source TEXT NOT NULL,
            at_ms INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS dsh_measurement_raw (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            key TEXT NOT NULL,
            value REAL NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_dsh_measurement_raw_key ON dsh_measurement_raw(key, id);",
    )
    .map_err(|e| e.to_string())
}

/// Add one observation for `key`. Rejects NaN and infinite values (fail-closed).
pub fn record_measure(
    conn: &Connection,
    key: &str,
    value: f64,
    unit: &str,
    source: &str,
    at_ms: i64,
) -> Result<(), String> {
    if !value.is_finite() {
        return Err("MEASURE_NOT_FINITE".to_string());
    }
    if key.is_empty() || source.is_empty() {
        return Err("MEASURE_KEY_OR_SOURCE_EMPTY".to_string());
    }
    ensure_table(conn)?;
    // One key, one source: mixing sources would make the mean meaningless.
    let existing: Option<String> = conn
        .query_row("SELECT source FROM dsh_measurement WHERE key = ?1", params![key], |r| r.get(0))
        .ok();
    if existing.as_deref().is_some_and(|e| e != source) {
        return Err("MEASURE_SOURCE_MISMATCH".to_string());
    }
    conn.execute(
        "INSERT INTO dsh_measurement_raw (key, value) VALUES (?1, ?2)",
        params![key, value],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "DELETE FROM dsh_measurement_raw WHERE key = ?1 AND id <= (
            SELECT id FROM dsh_measurement_raw WHERE key = ?1 ORDER BY id DESC LIMIT 1 OFFSET ?2)",
        params![key, RAW_KEEP],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO dsh_measurement (key, sum, samples, unit, source, at_ms)
         VALUES (?1, ?2, 1, ?3, ?4, ?5)
         ON CONFLICT(key) DO UPDATE SET
            sum = sum + excluded.sum,
            samples = samples + 1,
            unit = excluded.unit,
            source = excluded.source,
            at_ms = excluded.at_ms",
        params![key, value, unit, source, at_ms],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Read `key`; `Unmeasured` below [`MIN_SAMPLES`] or when the key is absent.
pub fn read_measure(conn: &Connection, key: &str) -> Result<Measured, String> {
    ensure_table(conn)?;
    let row = conn
        .query_row(
            "SELECT sum, samples, unit, source FROM dsh_measurement WHERE key = ?1",
            params![key],
            |r| Ok((r.get::<_, f64>(0)?, r.get::<_, u32>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)),
        )
        .ok();
    Ok(match row {
        Some((sum, samples, unit, source)) if samples >= MIN_SAMPLES => {
            Measured::Value { mean: sum / f64::from(samples), samples, unit, source }
        }
        _ => Measured::Unmeasured,
    })
}

/// Record one real observation of a Master Profile metric (`fpy`, `tei` or `tea`, in basis points).
/// `drp` and `eps` are never recorded: `drp` is an accumulator and `eps` is derived from the others.
/// Callers pass the real source (e.g. `tool_trace`); a synthetic input must not be recorded at all.
pub fn record_profile_sample(
    conn: &Connection,
    slot_id: u16,
    metric: &str,
    value_bp: u16,
    source: &str,
    at_ms: i64,
) -> Result<(), String> {
    if !matches!(metric, "fpy" | "tei" | "tea") {
        return Err("MEASURE_PROFILE_METRIC_NOT_SAMPLED".to_string());
    }
    record_measure(conn, &format!("profile.{slot_id}.{metric}"), f64::from(value_bp), "bp", source, at_ms)
}

/// Record the FIRST Audit Gate verdict of a ticket as one first-pass-yield sample for the brain
/// that worked it (`worker.<brain>.fpy`, 10000 = passed first time, 0 = failed first time, source
/// `audit_gate`). Later verdicts of the same ticket (corrective retries, re-runs) record nothing,
/// so a ticket counts once. The caller must only pass a verdict that a mechanical check produced.
/// Returns whether a sample was recorded.
pub fn record_first_audit_verdict(
    conn: &Connection,
    ticket_id: &str,
    brain_code: &str,
    passed: bool,
    at_ms: i64,
) -> Result<bool, String> {
    if ticket_id.trim().is_empty() || brain_code.trim().is_empty() {
        return Err("MEASURE_TICKET_OR_BRAIN_EMPTY".to_string());
    }
    ensure_table(conn)?;
    conn.execute(
        "CREATE TABLE IF NOT EXISTS dsh_measurement_ticket_seen (ticket_id TEXT PRIMARY KEY, at_ms INTEGER NOT NULL)",
        [],
    )
    .map_err(|e| e.to_string())?;
    let fresh = conn
        .execute(
            "INSERT OR IGNORE INTO dsh_measurement_ticket_seen (ticket_id, at_ms) VALUES (?1, ?2)",
            params![ticket_id, at_ms],
        )
        .map_err(|e| e.to_string())?
        == 1;
    if !fresh {
        return Ok(false);
    }
    record_measure(
        conn,
        &format!("worker.{brain_code}.fpy"),
        if passed { 10_000.0 } else { 0.0 },
        "bp",
        "audit_gate",
        at_ms,
    )?;
    Ok(true)
}

/// Remember which Master Profile slot built a ticket, so the ticket's Audit Gate verdict can be
/// filed under that profile. The first link for a ticket wins.
pub fn link_ticket_profile(conn: &Connection, ticket_id: &str, slot_id: u16) -> Result<(), String> {
    if ticket_id.trim().is_empty() {
        return Err("MEASURE_TICKET_EMPTY".to_string());
    }
    conn.execute(
        "CREATE TABLE IF NOT EXISTS dsh_measurement_ticket_profile (ticket_id TEXT PRIMARY KEY, slot_id INTEGER NOT NULL)",
        [],
    )
    .map_err(|e| e.to_string())?;
    let fresh = conn
        .execute(
            "INSERT OR IGNORE INTO dsh_measurement_ticket_profile (ticket_id, slot_id) VALUES (?1, ?2)",
            params![ticket_id, slot_id],
        )
        .map_err(|e| e.to_string())?
        == 1;
    if !fresh {
        return Ok(());
    }
    // The worker may have reached the ticket's first Audit Gate verdict before this link was
    // written: that verdict was kept aside and is filed now, exactly once.
    ensure_orphan_table(conn)?;
    let orphan: Option<(bool, i64, i64)> = conn
        .query_row(
            "SELECT passed, tokens, at_ms FROM dsh_measurement_orphan_verdict WHERE ticket_id = ?1",
            params![ticket_id],
            |r| Ok((r.get::<_, i64>(0)? != 0, r.get(1)?, r.get(2)?)),
        )
        .ok();
    if let Some((passed, tokens, at_ms)) = orphan {
        conn.execute("DELETE FROM dsh_measurement_orphan_verdict WHERE ticket_id = ?1", params![ticket_id])
            .map_err(|e| e.to_string())?;
        file_profile_outcome(conn, slot_id, passed, tokens.max(0) as u64, at_ms)?;
    }
    Ok(())
}

fn ensure_orphan_table(conn: &Connection) -> Result<(), String> {
    conn.execute(
        "CREATE TABLE IF NOT EXISTS dsh_measurement_orphan_verdict (ticket_id TEXT PRIMARY KEY, passed INTEGER NOT NULL, tokens INTEGER NOT NULL, at_ms INTEGER NOT NULL)",
        [],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Add the tokens one worker attempt spent on `ticket_id` and return the ticket's total over all
/// attempts so far (transient retries and corrective re-runs included), so TEI is not computed
/// from the last attempt alone.
pub fn add_ticket_tokens(conn: &Connection, ticket_id: &str, tokens: u64) -> Result<u64, String> {
    conn.execute(
        "CREATE TABLE IF NOT EXISTS dsh_measurement_ticket_tokens (ticket_id TEXT PRIMARY KEY, tokens INTEGER NOT NULL)",
        [],
    )
    .map_err(|e| e.to_string())?;
    let add = tokens.min(i64::MAX as u64) as i64;
    conn.execute(
        "INSERT INTO dsh_measurement_ticket_tokens (ticket_id, tokens) VALUES (?1, ?2)
         ON CONFLICT(ticket_id) DO UPDATE SET tokens = tokens + excluded.tokens",
        params![ticket_id, add],
    )
    .map_err(|e| e.to_string())?;
    conn.query_row(
        "SELECT tokens FROM dsh_measurement_ticket_tokens WHERE ticket_id = ?1",
        params![ticket_id],
        |r| r.get::<_, i64>(0),
    )
    .map(|t| t.max(0) as u64)
    .map_err(|e| e.to_string())
}

/// Profile slot linked to `ticket_id`, if any.
#[must_use]
pub fn profile_for_ticket(conn: &Connection, ticket_id: &str) -> Option<u16> {
    conn.query_row(
        "SELECT slot_id FROM dsh_measurement_ticket_profile WHERE ticket_id = ?1",
        params![ticket_id],
        |r| r.get::<_, u16>(0),
    )
    .ok()
}

/// File the FIRST Audit Gate verdict of a ticket under the profile that built it:
/// `profile.<slot>.fpy` (10000 passed first time, 0 failed first time) and, for a pass with
/// `tokens > 0`, `profile.<slot>.tei` = how far this ticket's tokens are below the profile's own
/// median of earlier passed tickets (`median * 10000 / tokens`, capped at 10000). There is no
/// assumed baseline: TEI is recorded only once [`MIN_SAMPLES`] earlier passed tickets exist.
/// Call only when [`record_first_audit_verdict`] recorded the verdict (once per ticket).
/// Returns whether the ticket is linked to a profile.
pub fn record_profile_ticket_outcome(
    conn: &Connection,
    ticket_id: &str,
    passed: bool,
    tokens: u64,
    at_ms: i64,
) -> Result<bool, String> {
    ensure_table(conn)?;
    conn.execute(
        "CREATE TABLE IF NOT EXISTS dsh_measurement_ticket_profile (ticket_id TEXT PRIMARY KEY, slot_id INTEGER NOT NULL)",
        [],
    )
    .map_err(|e| e.to_string())?;
    let Some(slot) = profile_for_ticket(conn, ticket_id) else {
        // Not linked yet (the chat turn that opened it may still be running): keep the verdict
        // aside; `link_ticket_profile` files it when the link arrives.
        ensure_orphan_table(conn)?;
        conn.execute(
            "INSERT OR IGNORE INTO dsh_measurement_orphan_verdict (ticket_id, passed, tokens, at_ms) VALUES (?1, ?2, ?3, ?4)",
            params![ticket_id, i64::from(passed), tokens.min(i64::MAX as u64) as i64, at_ms],
        )
        .map_err(|e| e.to_string())?;
        return Ok(false);
    };
    file_profile_outcome(conn, slot, passed, tokens, at_ms)?;
    Ok(true)
}

/// FPY sample, and for a pass with tokens a TEI sample against the profile's own median.
fn file_profile_outcome(conn: &Connection, slot: u16, passed: bool, tokens: u64, at_ms: i64) -> Result<(), String> {
    ensure_table(conn)?;
    record_profile_sample(conn, slot, "fpy", if passed { 10_000 } else { 0 }, "audit_gate", at_ms)?;
    if passed && tokens > 0 {
        let key = format!("profile.{slot}.task_tokens");
        let mut stmt = conn
            .prepare("SELECT value FROM dsh_measurement_raw WHERE key = ?1 ORDER BY value")
            .map_err(|e| e.to_string())?;
        let prior: Vec<f64> = stmt
            .query_map(params![key], |r| r.get::<_, f64>(0))
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();
        if prior.len() >= MIN_SAMPLES as usize {
            let mid = prior.len() / 2;
            let median = if prior.len() % 2 == 1 {
                prior[mid]
            } else {
                (prior[mid - 1] + prior[mid]) / 2.0
            };
            let tei = (median * 10_000.0 / tokens as f64).clamp(0.0, 10_000.0).round() as u16;
            record_profile_sample(conn, slot, "tei", tei, "audit_gate", at_ms)?;
        }
        record_measure(conn, &key, tokens as f64, "tokens", "audit_gate", at_ms)?;
    }
    Ok(())
}

/// Map a real agent-loop tool name to one of the canonical direct-tool codes. Tools with no
/// honest counterpart return `None` and stay unmeasured (never forced onto a code).
#[must_use]
pub fn canonical_tool_code(agent_tool_name: &str) -> Option<&'static str> {
    match agent_tool_name {
        "read_workspace_file" => Some("RUST_PI_FS_READ"),
        "patch_worktree_file" | "write_worktree_file" => Some("RUST_PI_FS_EDIT_AST"),
        "search_workspace_text" => Some("RUST_PI_RG_SEARCH"),
        "exec_worktree_cmd" | "cargo_check" => Some("RUST_PI_BASH_SANDBOX"),
        _ => None,
    }
}

/// Record one real tool call: latency in microseconds and success (10000 bp or 0).
/// Unmapped tools record nothing. Source is always `agent_loop`.
pub fn record_tool_call(
    conn: &Connection,
    agent_tool_name: &str,
    ok: bool,
    elapsed_us: u64,
    at_ms: i64,
) -> Result<bool, String> {
    let Some(code) = canonical_tool_code(agent_tool_name) else {
        return Ok(false);
    };
    record_measure(conn, &format!("tool.{code}.latency_us"), elapsed_us as f64, "us", "agent_loop", at_ms)?;
    record_measure(conn, &format!("tool.{code}.success_bp"), if ok { 10_000.0 } else { 0.0 }, "bp", "agent_loop", at_ms)?;
    Ok(true)
}

/// Load measured latency and success into the canonical tools of `mem`, by tool code. A tool keeps
/// "unmeasured" for a metric without enough real samples. Values are clamped so a measurement can
/// never land on the unmeasured marker. Returns how many tools got at least one measured metric.
pub fn load_tool_measurements(
    conn: &Connection,
    mem: &mut crate::EndogenousSuperMemory,
) -> Result<usize, String> {
    let mut touched = 0usize;
    for tool in &mut mem.direct_tools {
        let code = crate::unpack_tag(&tool.tool_code);
        let mut any = false;
        if let Measured::Value { mean, .. } = read_p95(conn, &format!("tool.{code}.latency_us"))? {
            tool.p95_latency_us = mean.clamp(0.0, f64::from(crate::UNMEASURED_US - 1)) as u32;
            any = true;
        }
        if let Measured::Value { mean, .. } = read_measure(conn, &format!("tool.{code}.success_bp"))? {
            tool.success_rate_bp = mean.clamp(0.0, 10_000.0) as u16;
            any = true;
        }
        tool.utility_score_bp = crate::compute_tool_ups_bp(tool.success_rate_bp, tool.p95_latency_us, tool.hop_count);
        if any {
            touched += 1;
        }
    }
    Ok(touched)
}

/// Load measured profile scores (`profile.<slot>.fpy|tei|tea`) into the profiles of `mem`. A
/// component without [`MIN_SAMPLES`] real samples stays unmeasured, so EPS stays "unmeasured"
/// until FPY, TEI and TEA are all measured. Returns how many profiles got at least one measured
/// component.
pub fn load_profile_measurements(
    conn: &Connection,
    mem: &mut crate::EndogenousSuperMemory,
) -> Result<usize, String> {
    let mut touched = 0usize;
    for p in &mut mem.profiles {
        let slot = p.slot_id;
        let mut any = false;
        for (metric, field) in [("fpy", &mut p.fpy_bp), ("tei", &mut p.tei_bp), ("tea", &mut p.tea_bp)] {
            // The measurement log is the only source: a value kept in memory or in the DB#1 image
            // (for example a one-sample EMA) never stands in for a missing measurement.
            *field = match read_measure(conn, &format!("profile.{slot}.{metric}"))? {
                Measured::Value { mean, .. } => {
                    any = true;
                    mean.clamp(0.0, 10_000.0) as u16
                }
                Measured::Unmeasured => crate::UNMEASURED_BP,
            };
        }
        p.eps_bp = crate::compute_eps_bp(p.fpy_bp, p.tei_bp, p.tea_bp, p.drp_bp);
        if any {
            touched += 1;
        }
    }
    Ok(touched)
}

/// 95th percentile (nearest rank) over the kept raw observations of `key`;
/// `Unmeasured` below [`MIN_SAMPLES`] observations.
pub fn read_p95(conn: &Connection, key: &str) -> Result<Measured, String> {
    ensure_table(conn)?;
    let mut stmt = conn
        .prepare("SELECT value FROM dsh_measurement_raw WHERE key = ?1 ORDER BY value ASC")
        .map_err(|e| e.to_string())?;
    let vals: Vec<f64> = stmt
        .query_map(params![key], |r| r.get::<_, f64>(0))
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();
    if vals.len() < MIN_SAMPLES as usize {
        return Ok(Measured::Unmeasured);
    }
    let rank = ((vals.len() as f64) * 0.95).ceil() as usize;
    let (unit, source) = conn
        .query_row(
            "SELECT unit, source FROM dsh_measurement WHERE key = ?1",
            params![key],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .map_err(|e| e.to_string())?;
    Ok(Measured::Value { mean: vals[rank.clamp(1, vals.len()) - 1], samples: vals.len() as u32, unit, source })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unmeasured_until_enough_samples_then_a_real_mean() {
        let c = Connection::open_in_memory().unwrap();
        assert_eq!(read_measure(&c, "tool.1.p95_us").unwrap(), Measured::Unmeasured);
        for v in [100.0, 200.0, 300.0, 400.0] {
            record_measure(&c, "tool.1.p95_us", v, "us", "agent_loop", 1).unwrap();
        }
        assert_eq!(read_measure(&c, "tool.1.p95_us").unwrap(), Measured::Unmeasured);
        record_measure(&c, "tool.1.p95_us", 500.0, "us", "agent_loop", 2).unwrap();
        match read_measure(&c, "tool.1.p95_us").unwrap() {
            Measured::Value { mean, samples, unit, source } => {
                assert_eq!(samples, 5);
                assert!((mean - 300.0).abs() < 1e-9);
                assert_eq!((unit.as_str(), source.as_str()), ("us", "agent_loop"));
            }
            other => panic!("expected a value, got {other:?}"),
        }
    }

    #[test]
    fn profile_ticket_outcome_files_fpy_and_tei_under_the_building_profile() {
        let c = Connection::open_in_memory().unwrap();
        // A ticket no profile built records nothing.
        assert!(!record_profile_ticket_outcome(&c, "T0", true, 1_000, 1).unwrap());
        assert_eq!(read_measure(&c, "profile.3.fpy").unwrap(), Measured::Unmeasured);
        // Five passed tickets of 1000 tokens each: FPY samples, but no TEI yet (no earlier median).
        for i in 0..5 {
            let id = format!("T{}", i + 1);
            link_ticket_profile(&c, &id, 3).unwrap();
            assert!(record_profile_ticket_outcome(&c, &id, true, 1_000, 10 + i).unwrap());
        }
        assert!(matches!(read_measure(&c, "profile.3.fpy").unwrap(), Measured::Value { samples: 5, .. }));
        assert_eq!(read_measure(&c, "profile.3.tei").unwrap(), Measured::Unmeasured);
        // Sixth ticket uses 500 tokens: median 1000 -> TEI capped at 10000. Seventh uses 2000 -> 5000.
        for (i, toks) in [500u64, 2_000].iter().enumerate() {
            let id = format!("U{i}");
            link_ticket_profile(&c, &id, 3).unwrap();
            record_profile_ticket_outcome(&c, &id, true, *toks, 20 + i as i64).unwrap();
        }
        let raw: Vec<f64> = c
            .prepare("SELECT value FROM dsh_measurement_raw WHERE key = 'profile.3.tei' ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        assert_eq!(raw, vec![10_000.0, 5_000.0]);
        // A failed ticket counts as FPY 0 and records no TEI; the first link wins.
        link_ticket_profile(&c, "F1", 3).unwrap();
        link_ticket_profile(&c, "F1", 9).unwrap();
        assert_eq!(profile_for_ticket(&c, "F1"), Some(3));
        record_profile_ticket_outcome(&c, "F1", false, 800, 30).unwrap();
        let fpy_samples: i64 = c
            .query_row("SELECT samples FROM dsh_measurement WHERE key='profile.3.fpy'", [], |r| r.get(0))
            .unwrap();
        let tei_samples: i64 = c
            .query_row("SELECT samples FROM dsh_measurement WHERE key='profile.3.tei'", [], |r| r.get(0))
            .unwrap();
        assert_eq!((fpy_samples, tei_samples), (8, 2));
    }

    #[test]
    fn ticket_tokens_add_up_over_attempts() {
        let c = Connection::open_in_memory().unwrap();
        assert_eq!(add_ticket_tokens(&c, "T", 3_000).unwrap(), 3_000);
        assert_eq!(add_ticket_tokens(&c, "T", 800).unwrap(), 3_800);
        assert_eq!(add_ticket_tokens(&c, "U", 0).unwrap(), 0);
    }

    #[test]
    fn verdict_before_link_is_filed_once_when_the_link_arrives() {
        let c = Connection::open_in_memory().unwrap();
        // Worker reached the verdict first: nothing filed yet, verdict kept aside.
        assert!(!record_profile_ticket_outcome(&c, "EARLY", true, 900, 1).unwrap());
        assert_eq!(c.query_row("SELECT COUNT(*) FROM dsh_measurement WHERE key LIKE 'profile.%'", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        // The chat turn links it: the kept verdict is filed now.
        link_ticket_profile(&c, "EARLY", 7).unwrap();
        let fpy: (f64, i64) = c
            .query_row("SELECT sum, samples FROM dsh_measurement WHERE key='profile.7.fpy'", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(fpy, (10_000.0, 1));
        // Linking again files nothing more.
        link_ticket_profile(&c, "EARLY", 7).unwrap();
        let n: i64 = c.query_row("SELECT samples FROM dsh_measurement WHERE key='profile.7.fpy'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn profile_measurements_load_and_eps_needs_all_three_components() {
        let c = Connection::open_in_memory().unwrap();
        let mut mem = crate::EndogenousSuperMemory::new();
        let slot = mem.spawn_project_tribunal_specialist("MEAS_A", crate::DivisionId::TribunalQaAndCyberSecurity);
        let other = mem.spawn_project_tribunal_specialist("MEAS_B", crate::DivisionId::TribunalQaAndCyberSecurity);
        for p in &mut mem.profiles {
            p.fpy_bp = crate::UNMEASURED_BP;
            p.tei_bp = crate::UNMEASURED_BP;
            p.tea_bp = crate::UNMEASURED_BP;
            p.eps_bp = crate::UNMEASURED_BP;
        }
        let (i0, i1) = (
            mem.profiles.iter().position(|p| p.slot_id == slot).unwrap(),
            mem.profiles.iter().position(|p| p.slot_id == other).unwrap(),
        );
        for _ in 0..5 {
            record_profile_sample(&c, slot, "tea", 10_000, "tool_trace", 1).unwrap();
            record_profile_sample(&c, slot, "fpy", 10_000, "audit_gate", 1).unwrap();
        }
        // FPY and TEA measured, TEI not: no EPS.
        assert_eq!(load_profile_measurements(&c, &mut mem).unwrap(), 1);
        assert_eq!(mem.profiles[i0].fpy_bp, 10_000);
        assert_eq!(mem.profiles[i0].tea_bp, 10_000);
        assert_eq!(mem.profiles[i0].eps_bp, crate::UNMEASURED_BP);
                assert_eq!(mem.profiles[i1].eps_bp, crate::UNMEASURED_BP, "an untouched profile stays unmeasured");
        for _ in 0..5 {
            record_profile_sample(&c, slot, "tei", 5_000, "audit_gate", 2).unwrap();
        }
        assert_eq!(load_profile_measurements(&c, &mut mem).unwrap(), 1);
        // 0.50*10000 + 0.30*5000 + 0.20*10000 = 8500 (DRP unmeasured counts as 0).
        assert_eq!(mem.profiles[i0].eps_bp, 8_500);
        // A score held only in memory (one-sample EMA, DB#1 image) is not a measurement.
        mem.profiles[i1].tea_bp = 10_000;
        mem.profiles[i1].eps_bp = 9_000;
        record_profile_sample(&c, other, "tea", 10_000, "tool_trace", 3).unwrap();
        for _ in 0..5 {
            record_profile_sample(&c, other, "fpy", 10_000, "audit_gate", 3).unwrap();
            record_profile_sample(&c, other, "tei", 10_000, "audit_gate", 3).unwrap();
        }
        load_profile_measurements(&c, &mut mem).unwrap();
        assert_eq!(mem.profiles[i1].tea_bp, crate::UNMEASURED_BP);
        assert_eq!(mem.profiles[i1].eps_bp, crate::UNMEASURED_BP, "EPS needs TEA measured in the log");
    }

    #[test]
    fn rejects_nan_infinity_and_missing_source() {
        let c = Connection::open_in_memory().unwrap();
        assert!(record_measure(&c, "k", f64::NAN, "us", "s", 1).is_err());
        assert!(record_measure(&c, "k", f64::INFINITY, "us", "s", 1).is_err());
        assert!(record_measure(&c, "k", 1.0, "us", "", 1).is_err());
        assert_eq!(read_measure(&c, "k").unwrap(), Measured::Unmeasured);
    }

    #[test]
    fn profile_samples_accept_only_sampled_metrics_with_a_real_source() {
        let c = Connection::open_in_memory().unwrap();
        for _ in 0..5 {
            record_profile_sample(&c, 4, "tea", 10_000, "tool_trace", 1).unwrap();
        }
        match read_measure(&c, "profile.4.tea").unwrap() {
            Measured::Value { mean, source, .. } => {
                assert!((mean - 10_000.0).abs() < 1e-9);
                assert_eq!(source, "tool_trace");
            }
            other => panic!("expected a value, got {other:?}"),
        }
        assert!(record_profile_sample(&c, 4, "drp", 100, "tool_trace", 1).is_err());
        assert!(record_profile_sample(&c, 4, "eps", 100, "tool_trace", 1).is_err());
        assert!(record_profile_sample(&c, 4, "tea", 100, "", 1).is_err());
    }

    #[test]
    fn tool_calls_map_honestly_and_unmapped_tools_stay_unmeasured() {
        let c = Connection::open_in_memory().unwrap();
        assert!(!record_tool_call(&c, "web_search", true, 900, 1).unwrap());
        assert_eq!(read_measure(&c, "tool.RUST_PI_FS_READ.latency_us").unwrap(), Measured::Unmeasured);
        for us in [100u64, 200, 300, 400, 5000] {
            assert!(record_tool_call(&c, "read_workspace_file", true, us, 1).unwrap());
        }
        match read_p95(&c, "tool.RUST_PI_FS_READ.latency_us").unwrap() {
            Measured::Value { mean, .. } => assert!((mean - 5000.0).abs() < 1e-9),
            other => panic!("expected a value, got {other:?}"),
        }
        match read_measure(&c, "tool.RUST_PI_FS_READ.success_bp").unwrap() {
            Measured::Value { mean, source, .. } => {
                assert!((mean - 10_000.0).abs() < 1e-9);
                assert_eq!(source, "agent_loop");
            }
            other => panic!("expected a value, got {other:?}"),
        }
    }

    #[test]
    fn measurements_load_into_tools_and_missing_ones_stay_unmeasured() {
        let c = Connection::open_in_memory().unwrap();
        for us in [100u64, 110, 120, 130, 140] {
            record_tool_call(&c, "read_workspace_file", true, us, 1).unwrap();
        }
        let mut mem = crate::EndogenousSuperMemory::new();
        mem.direct_tools = crate::build_canonical_direct_tools();
        assert_eq!(load_tool_measurements(&c, &mut mem).unwrap(), 1);
        let read = mem.direct_tools.iter().find(|t| crate::unpack_tag(&t.tool_code) == "RUST_PI_FS_READ").unwrap();
        assert_eq!(read.p95_latency_us, 140);
        assert_eq!(read.success_rate_bp, 10_000);
        assert_ne!(read.utility_score_bp, crate::UNMEASURED_BP);
        let other = mem.direct_tools.iter().find(|t| crate::unpack_tag(&t.tool_code) == "RUST_PI_RG_SEARCH").unwrap();
        assert_eq!(other.p95_latency_us, crate::UNMEASURED_US);
        assert_eq!(other.utility_score_bp, crate::UNMEASURED_BP);
    }

    #[test]
    fn a_ticket_counts_once_at_its_first_audit_verdict() {
        let c = Connection::open_in_memory().unwrap();
        assert!(record_first_audit_verdict(&c, "T1", "api", false, 1).unwrap());
        // The corrective retry passes later: no second sample for the same ticket.
        assert!(!record_first_audit_verdict(&c, "T1", "api", true, 2).unwrap());
        for i in 2..=5 {
            assert!(record_first_audit_verdict(&c, &format!("T{i}"), "api", true, i64::from(i)).unwrap());
        }
        match read_measure(&c, "worker.api.fpy").unwrap() {
            Measured::Value { mean, samples, source, .. } => {
                assert_eq!(samples, 5);
                assert!((mean - 8_000.0).abs() < 1e-9, "1 miss + 4 passes = 80%, got {mean}");
                assert_eq!(source, "audit_gate");
            }
            other => panic!("expected a value, got {other:?}"),
        }
        assert_eq!(read_measure(&c, "worker.vivy.fpy").unwrap(), Measured::Unmeasured);
        assert!(record_first_audit_verdict(&c, " ", "api", true, 1).is_err());
        // A profile score is never touched by this path.
        assert_eq!(read_measure(&c, "profile.1.fpy").unwrap(), Measured::Unmeasured);
    }

    #[test]
    fn p95_is_a_real_percentile_and_needs_enough_samples() {
        let c = Connection::open_in_memory().unwrap();
        for v in 1..=4 {
            record_measure(&c, "t", f64::from(v), "us", "agent_loop", 1).unwrap();
        }
        assert_eq!(read_p95(&c, "t").unwrap(), Measured::Unmeasured);
        for v in 5..=20 {
            record_measure(&c, "t", f64::from(v), "us", "agent_loop", 1).unwrap();
        }
        match read_p95(&c, "t").unwrap() {
            Measured::Value { mean, samples, .. } => {
                assert_eq!(samples, 20);
                assert!((mean - 19.0).abs() < 1e-9, "p95 of 1..=20 is 19, got {mean}");
            }
            other => panic!("expected a value, got {other:?}"),
        }
    }

    #[test]
    fn a_key_refuses_a_second_source_and_raw_samples_are_capped() {
        let c = Connection::open_in_memory().unwrap();
        record_measure(&c, "k", 1.0, "us", "agent_loop", 1).unwrap();
        assert_eq!(record_measure(&c, "k", 2.0, "us", "audit_gate", 2), Err("MEASURE_SOURCE_MISMATCH".to_string()));
        for i in 0..(RAW_KEEP + 50) {
            record_measure(&c, "k", i as f64, "us", "agent_loop", 3).unwrap();
        }
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM dsh_measurement_raw WHERE key='k'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, RAW_KEEP);
    }
}
