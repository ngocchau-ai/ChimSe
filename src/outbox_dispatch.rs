//! Outbox dispatcher with urgency (always-on spec, step 9).
//!
//! Every queued message has an [`Urgency`]:
//! - `immediate`: escalations, breaker trips, anything the owner must act on. Sent on the next
//!   daemon tick, in queue order per channel. Never dropped: a failing one is retried with
//!   backoff (1 min doubling to 30 min) and holds back later messages of its channel.
//! - `digest`: information (Vivy answered a worker, a retry started). Grouped per channel and
//!   sent once the oldest has waited [`DIGEST_WINDOW_MS`] or [`DIGEST_MAX_ITEMS`] are waiting,
//!   split into parts of at most [`DIGEST_MAX_CHARS`]. Dropped after
//!   [`MAX_DIGEST_FAILURES`] failed attempts.
//!
//! Each message is claimed (`pending -> sending`) before delivery, so two dispatchers never
//! send it twice. A message newer than [`INLINE_GRACE_MS`] is left alone: code that shows a
//! message in the console itself queues it and marks it sent a moment later.
//! Messages never attempted and older than [`STALE_AFTER_MS`] are dropped as stale (backlog
//! from before the dispatcher existed must not flood the owner).
//!
//! Delivery is injected (`deliver(channel, text)`), so the logic is tested without network.

use crate::dsh_store::{DshChannelRef, DshDomainStore, DshOutboundReceipt, OutboxReplyStatus, Urgency};

/// How long the oldest digest item may wait before the digest is sent.
pub const DIGEST_WINDOW_MS: i64 = 30 * 60 * 1_000;
/// A digest is sent at once when this many items wait.
pub const DIGEST_MAX_ITEMS: usize = 20;
/// Longest digest message; more items go into the next part.
pub const DIGEST_MAX_CHARS: usize = 3_500;
/// Longest single note inside a digest.
pub const DIGEST_NOTE_MAX_CHARS: usize = 400;
/// Failed attempts before a digest item is dropped (immediate messages are never dropped).
pub const MAX_DIGEST_FAILURES: u32 = 10;
/// Newer messages are left to the code that queued them (it may settle them inline).
pub const INLINE_GRACE_MS: i64 = 5_000;
/// Never-attempted messages older than this are dropped as stale.
pub const STALE_AFTER_MS: i64 = 24 * 60 * 60 * 1_000;
const BACKOFF_FIRST_MS: i64 = 60_000;
const BACKOFF_MAX_MS: i64 = 30 * 60 * 1_000;
/// Pending rows read per tick.
const BATCH: usize = 200;

/// What one dispatch pass did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DispatchReport {
    pub immediate_sent: usize,
    pub digests_sent: usize,
    pub digest_items_sent: usize,
    pub failed: usize,
    pub dropped: usize,
    pub stale_dropped: usize,
}

/// Wait before the next attempt after `failures` failed ones.
pub fn backoff_ms(failures: u32) -> i64 {
    let shift = failures.saturating_sub(1).min(10);
    (BACKOFF_FIRST_MS << shift).min(BACKOFF_MAX_MS)
}

fn one_note(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= DIGEST_NOTE_MAX_CHARS {
        flat
    } else {
        let mut s: String = flat.chars().take(DIGEST_NOTE_MAX_CHARS).collect();
        s.push('…');
        s
    }
}

/// Split digest items into messages of at most [`DIGEST_MAX_CHARS`]: `(text, item indices)`.
pub fn digest_parts(items: &[DshOutboundReceipt]) -> Vec<(String, Vec<usize>)> {
    let mut parts: Vec<(Vec<String>, Vec<usize>)> = Vec::new();
    let mut len = 0usize;
    for (i, r) in items.iter().enumerate() {
        let line = format!("• {}", one_note(&r.text));
        let n = line.chars().count() + 1;
        if parts.is_empty() || len + n > DIGEST_MAX_CHARS {
            parts.push((Vec::new(), Vec::new()));
            len = 0;
        }
        let last = parts.last_mut().expect("a part exists");
        last.0.push(line);
        last.1.push(i);
        len += n;
    }
    let total = parts.len();
    parts
        .into_iter()
        .enumerate()
        .map(|(k, (lines, idx))| {
            let head = if total > 1 {
                format!("📋 Tóm tắt {} cập nhật (phần {}/{}):", lines.len(), k + 1, total)
            } else {
                format!("📋 Tóm tắt {} cập nhật:", lines.len())
            };
            (format!("{head}\n{}", lines.join("\n")), idx)
        })
        .collect()
}

fn fail(
    store: &mut DshDomainStore,
    r: &DshOutboundReceipt,
    prior_failures: u32,
    err: &str,
    now_ms: i64,
    report: &mut DispatchReport,
) -> Result<(), String> {
    store.release_outbound(&r.id)?;
    let failures = store.note_outbound_failure(&r.id, err, now_ms, backoff_ms(prior_failures + 1))?;
    if r.urgency == Urgency::Digest && failures >= MAX_DIGEST_FAILURES {
        store.settle_outbound_reply(&r.id, OutboxReplyStatus::Dropped, Some(err))?;
        report.dropped += 1;
    } else {
        report.failed += 1;
    }
    Ok(())
}

fn chan_key(c: &DshChannelRef) -> String {
    format!("{}:{}", c.source, c.thread)
}

/// One pass over the pending outbox.
pub fn dispatch_once<F>(store: &mut DshDomainStore, now_ms: i64, mut deliver: F) -> Result<DispatchReport, String>
where
    F: FnMut(&DshChannelRef, &str) -> Result<(), String>,
{
    let mut report = DispatchReport::default();
    // Channels whose earlier immediate message is not deliverable now: later ones wait.
    let mut stalled: Vec<String> = Vec::new();
    let mut ready: Vec<(DshOutboundReceipt, u32)> = Vec::new();
    for (r, next_attempt, failures) in store.list_pending_outbound_with_due(BATCH)? {
        let age = now_ms.saturating_sub(r.created_ms);
        if failures == 0 && age > STALE_AFTER_MS {
            store.settle_outbound_reply(&r.id, OutboxReplyStatus::Dropped, Some("stale: never sent within 24 h"))?;
            report.stale_dropped += 1;
            continue;
        }
        let waiting = age < INLINE_GRACE_MS || (failures > 0 && next_attempt > now_ms);
        let key = chan_key(&r.channel);
        if waiting || stalled.contains(&key) {
            if r.urgency == Urgency::Immediate && !stalled.contains(&key) {
                stalled.push(key);
            }
            continue;
        }
        ready.push((r, failures));
    }

    for (r, failures) in ready.iter().filter(|(r, _)| r.urgency == Urgency::Immediate) {
        let key = chan_key(&r.channel);
        if stalled.contains(&key) || !store.claim_outbound(&r.id)? {
            continue;
        }
        match deliver(&r.channel, &r.text) {
            Ok(()) => {
                store.settle_outbound_reply(&r.id, OutboxReplyStatus::Sent, None)?;
                report.immediate_sent += 1;
            }
            Err(e) => {
                fail(store, r, *failures, &e, now_ms, &mut report)?;
                stalled.push(key);
            }
        }
    }

    let mut groups: Vec<(String, Vec<(DshOutboundReceipt, u32)>)> = Vec::new();
    for (r, f) in ready.into_iter().filter(|(r, _)| r.urgency == Urgency::Digest) {
        let key = chan_key(&r.channel);
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, items)) => items.push((r, f)),
            None => groups.push((key, vec![(r, f)])),
        }
    }
    for (key, items) in groups {
        if stalled.contains(&key) {
            continue;
        }
        let oldest = items.iter().map(|(r, _)| r.created_ms).min().unwrap_or(now_ms);
        if now_ms - oldest < DIGEST_WINDOW_MS && items.len() < DIGEST_MAX_ITEMS {
            continue;
        }
        let mut claimed: Vec<(DshOutboundReceipt, u32)> = Vec::new();
        for (r, f) in items {
            if store.claim_outbound(&r.id)? {
                claimed.push((r, f));
            }
        }
        if claimed.is_empty() {
            continue;
        }
        let receipts: Vec<DshOutboundReceipt> = claimed.iter().map(|(r, _)| r.clone()).collect();
        for (text, idx) in digest_parts(&receipts) {
            match deliver(&receipts[0].channel, &text) {
                Ok(()) => {
                    for &i in &idx {
                        store.settle_outbound_reply(&receipts[i].id, OutboxReplyStatus::Sent, None)?;
                    }
                    report.digests_sent += 1;
                    report.digest_items_sent += idx.len();
                }
                Err(e) => {
                    for &i in &idx {
                        fail(store, &claimed[i].0, claimed[i].1, &e, now_ms, &mut report)?;
                    }
                }
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    const G: i64 = INLINE_GRACE_MS;

    fn chan(source: &str) -> DshChannelRef {
        DshChannelRef {
            source: source.to_string(),
            thread: "t".to_string(),
            target_address: "a".to_string(),
        }
    }

    fn open() -> (std::path::PathBuf, DshDomainStore) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let db = std::env::temp_dir().join(format!(
            "vivy_outbox_{}_{}_{}.sqlite3",
            std::process::id(),
            crate::dsh_store::now_epoch_ms(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_file(&db);
        let s = DshDomainStore::open(&db).unwrap();
        (db, s)
    }

    fn collect(store: &mut DshDomainStore, now: i64) -> (DispatchReport, Vec<(String, String)>) {
        let mut sent = Vec::new();
        let r = dispatch_once(store, now, |c, t| {
            sent.push((c.source.clone(), t.to_string()));
            Ok(())
        })
        .unwrap();
        (r, sent)
    }

    #[test]
    fn immediate_goes_now_digest_waits_for_its_window() {
        let (db, mut s) = open();
        let t0 = 1_000_000;
        s.queue_outbound("m1", None, chan("web"), "Cần anh chốt cổng", Urgency::Immediate, t0).unwrap();
        s.queue_outbound("d1", None, chan("web"), "Vivy đã trả lời worker A", Urgency::Digest, t0).unwrap();
        s.queue_outbound("d2", None, chan("web"), "Việc B chạy lại lần 1", Urgency::Digest, t0 + 10).unwrap();

        let (r, sent) = collect(&mut s, t0 + 1);
        assert_eq!(r, DispatchReport::default(), "inside the inline grace nothing moves");
        assert!(sent.is_empty());

        let (r, sent) = collect(&mut s, t0 + G);
        assert_eq!((r.immediate_sent, r.digests_sent), (1, 0));
        assert_eq!(sent[0].1, "Cần anh chốt cổng");

        let (r, sent) = collect(&mut s, t0 + DIGEST_WINDOW_MS);
        assert_eq!((r.digests_sent, r.digest_items_sent), (1, 2));
        assert!(sent[0].1.starts_with("📋 Tóm tắt 2 cập nhật:"));
        assert!(sent[0].1.contains("worker A") && sent[0].1.contains("Việc B"));
        assert!(s.list_pending_outbound(10).unwrap().is_empty());
        let _ = std::fs::remove_file(&db);
    }

    #[test]
    fn a_full_digest_goes_early_and_channels_are_separate() {
        let (db, mut s) = open();
        for i in 0..DIGEST_MAX_ITEMS {
            s.queue_outbound(&format!("w{i}"), None, chan("web"), "x", Urgency::Digest, 5).unwrap();
        }
        s.queue_outbound("tg", None, chan("telegram"), "y", Urgency::Digest, 5).unwrap();
        let (r, sent) = collect(&mut s, 5 + G);
        assert_eq!(r.digests_sent, 1);
        assert_eq!(sent.iter().map(|(c, _)| c.as_str()).collect::<Vec<_>>(), vec!["web"]);
        assert_eq!(s.list_pending_outbound(10).unwrap().len(), 1, "telegram digest still waits");
        let _ = std::fs::remove_file(&db);
    }

    #[test]
    fn long_digests_are_split_and_notes_truncated() {
        let long = "chữ ".repeat(600);
        let items: Vec<DshOutboundReceipt> = (0..20)
            .map(|i| DshOutboundReceipt {
                id: format!("i{i}"),
                ticket_id: None,
                channel: chan("telegram"),
                text: long.clone(),
                status: OutboxReplyStatus::Pending,
                dropped_reason: None,
                created_ms: 0,
                urgency: Urgency::Digest,
            })
            .collect();
        let parts = digest_parts(&items);
        assert!(parts.len() > 1);
        assert!(parts.iter().all(|(t, _)| t.chars().count() <= DIGEST_MAX_CHARS + 80));
        assert_eq!(parts.iter().map(|(_, i)| i.len()).sum::<usize>(), 20, "every item in one part");
        assert!(parts[0].0.contains("(phần 1/"));
    }

    #[test]
    fn stale_backlog_is_dropped_not_sent() {
        let (db, mut s) = open();
        s.queue_outbound("old", None, chan("web"), "cũ", Urgency::Immediate, 1).unwrap();
        s.queue_outbound("new", None, chan("web"), "mới", Urgency::Immediate, STALE_AFTER_MS).unwrap();
        let (r, sent) = collect(&mut s, STALE_AFTER_MS + G + 10);
        assert_eq!((r.stale_dropped, r.immediate_sent), (1, 1));
        assert_eq!(sent, vec![("web".to_string(), "mới".to_string())]);
        let _ = std::fs::remove_file(&db);
    }

    #[test]
    fn a_failing_immediate_backs_off_holds_its_channel_and_is_never_dropped() {
        let (db, mut s) = open();
        s.queue_outbound("a", None, chan("telegram"), "first", Urgency::Immediate, 0).unwrap();
        s.queue_outbound("b", None, chan("telegram"), "second", Urgency::Immediate, 1).unwrap();
        s.queue_outbound("c", None, chan("web"), "other", Urgency::Immediate, 2).unwrap();
        let mut now = G + 10;
        let mut tries = Vec::new();
        for round in 0..15 {
            let r = dispatch_once(&mut s, now, |c, t| {
                tries.push(t.to_string());
                if c.source == "telegram" {
                    Err("no network".to_string())
                } else {
                    Ok(())
                }
            })
            .unwrap();
            if round == 0 {
                assert_eq!((r.immediate_sent, r.failed), (1, 1), "web goes, telegram held");
            }
            let again = dispatch_once(&mut s, now + 1, |_, t| {
                tries.push(format!("early:{t}"));
                Ok(())
            })
            .unwrap();
            assert_eq!(again.immediate_sent, 0, "no attempt inside the backoff");
            now += BACKOFF_MAX_MS;
        }
        assert!(!tries.iter().any(|t| t.contains("second")), "a later message waits behind a failing one");
        assert!(!tries.iter().any(|t| t.starts_with("early:")));
        let pending: Vec<String> = s.list_pending_outbound(10).unwrap().into_iter().map(|r| r.id).collect();
        assert_eq!(pending, vec!["a".to_string(), "b".to_string()], "immediate messages are kept");
        let (_, sent) = collect(&mut s, now);
        assert_eq!(sent.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>(), vec!["first", "second"]);
        let _ = std::fs::remove_file(&db);
    }

    #[test]
    fn a_claimed_message_is_not_sent_twice() {
        let (db, mut s) = open();
        s.queue_outbound("x", None, chan("web"), "một lần", Urgency::Immediate, 0).unwrap();
        assert!(s.claim_outbound("x").unwrap(), "another dispatcher holds the claim");
        let (r, sent) = collect(&mut s, G + 1);
        assert_eq!(r.immediate_sent, 0);
        assert!(sent.is_empty());
        assert_eq!(s.reset_stuck_sending_outbound().unwrap(), 1, "a crash leaves it sending");
        let (r, _) = collect(&mut s, G + 2);
        assert_eq!(r.immediate_sent, 1);
        let (r, _) = collect(&mut s, G + 3);
        assert_eq!(r.immediate_sent, 0);
        let _ = std::fs::remove_file(&db);
    }

    #[test]
    fn backoff_doubles_to_its_cap() {
        assert_eq!(backoff_ms(1), 60_000);
        assert_eq!(backoff_ms(2), 120_000);
        assert_eq!(backoff_ms(6), BACKOFF_MAX_MS);
        assert_eq!(backoff_ms(u32::MAX), BACKOFF_MAX_MS);
    }
}
