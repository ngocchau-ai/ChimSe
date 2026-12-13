# ChimSe

> *A little sparrow watching the ocean.*

[Tiếng Việt](README.md) | **English**

ChimSe is an autonomous agent **body** written in Rust: it accepts tasks, executes work inside isolated `git worktree` environments, enforces step-by-step mechanical verification, and records receipted execution trajectories. ChimSe does not implement its own brain; inference is served by an external model engine.

## Local-Model First

ChimSe is designed to run primarily with a **local model** on your own machine. Cloud API providers act strictly as fallbacks when no local engine is ready, or when you explicitly assign an API brain to a specific task.

- **Automatic Cautreo Engine Detection:** The brain router inspects local readiness for the Cautreo engine: the engine binary, backbone weight shards, tokenizer, and expert manifest. When ready, tasks targeting the `vivy` brain execute on the local engine without additional configuration.
- **Labeled Local Fallback When APIs Close:** When all configured API providers are unavailable (quota exhausted or missing credentials), tasks fail over to the local engine if ready, and the fallback source is explicitly labeled. If neither local nor API inference is available, tasks remain queued rather than fabricating outputs.
- **Per-Task Brain Routing:** Every task carries a `brain` field (`api` or `vivy`). Interactive chat defaults to `api` unless `chat_brain` is changed in `config/brain_policy.json`.
- **Dense Path Locked Out:** The router rejects configurations pointing to dense inference paths.

## Core Capabilities

- **Durable SQLite Task Queue (`WAL + FTS5`):** Restart recovery with worker leases and heartbeats.
- **Isolated `git worktree` Execution & Audit Gate:** Workers run inside dedicated git worktrees; every task carries a mandatory verification command (`verify_cmd`), and the Audit Gate only accepts completion when that verification passes. Unfalsifiable checks (`exit 0`, `|| true`, etc.) are rejected.
- **Fail-Closed Memory Firewall:** API-routed brains cannot read private local memory—including attempts via shell commands using globs, variables, recursive tree searches, or git history inspection—without explicit authorization.
- **Client-Side Per-Key API Quotas:** Per-minute, daily, and lifetime token budgets per API key, persisted across restarts and failing closed if counter state files are corrupted.
- **Honest Measurements (Zero Hardcoded Scores):** Profile metrics (`FPY`, `TEI`, `TEA`, `EPS`) only appear once sufficient mechanically verified samples exist; otherwise they explicitly report `"chưa đo"` (unmeasured).
- **Idle Self-Initiation:** When the queue is empty, ChimSe can open proposal tasks paired with real verification commands, bounded by an explicit toggle, minimum cooldown interval, and daily cap.
- **Desktop Application (`egui`):** `Goal -> Plan -> Task` workflow connected to the local daemon.

## Directory Structure

```text
src/              Rust body: queue, worker, tool loop, memory, safety, brain routing
src/body_organs/  OS / sandbox senses
organs/           Endogenous organs (ecc_organ, re_organ)
desktop/          Desktop UI application (egui)
config/           Configuration templates (no secrets)
docs/             Architecture documentation
```

The standalone verification `arena` is not included in this release.

## Build & Verify

```text
cargo build --release
cargo test --lib
cargo clippy --all-targets -- -D warnings
```

- The local HTTP daemon listens on `127.0.0.1:3000` by default; status and control routes require authentication (admin token stored in `config/admin_token.secret`).
- Copy `config/brain_policy.example.json` to `config/brain_policy.json` to configure provider order, quota limits, and idle self-initiation policy.
- API keys belong in `config/api_vault.conf` (listed in `.gitignore`; never commit secrets).
- Some tests reference local fixtures (e.g., `DB#1` memory snapshots or local source archives under `vendor_raw/`) that are omitted from this public repository and will report missing files if absent. On a clean machine (13 December 2026): 271 tests pass, 22 fail; 21 of those miss DB#1 or memory files, 1 misses a system command in the sandbox (exit code 127).

## Running with a local model via Cautreo

ChimSe talks to its engine over an OpenAI-style API, so it runs with `cautreo-server` from [Cautreo](https://github.com/ngocchau-ai/Cautreo) (the Rust engine) on the same machine.

- **Lean prompts for capable models.** The 13 December 2026 cleanup cut the system prompt and tool schemas from 7.4 KB to 3.4 KB; the first call went from 2655 to 1263 tokens.
- **Keep the system prompt byte-for-byte stable between turns.** `cautreo-server` shares a prompt prefix cache across requests and reuses only an exact prefix. Measured on Qwen4-35B-A3B 2-bit under a 6 GB RAM cap: six chat requests on one 1.35k-token system prompt went from 464 s to 97 s. A clock or counter in the system prompt defeats this.
- **Known limits.** The 1-bit Qwen4-35B-A3B file (IQ1_S) is too weak: it made no tool calls in ChimSe. The 2-bit file (IQ2_XXS) passes a 32k-token needle test (about 38 min on 4 vCPU), but has **not been tried** with ChimSe's tool loop.

## Ecosystem & Technical Report

- **Website:** [https://ngocchau.ap.vn](https://ngocchau.ap.vn)
- **Unified Technical Report (Vivy · Cautreo v3 · ChimSe):** [HTML Report](https://ngocchau.ap.vn/research/report.html) · [PDF Report](https://ngocchau.ap.vn/research/report.pdf)
- **Hugging Face:** [https://huggingface.co/ngocchau-ai](https://huggingface.co/ngocchau-ai)

## License

Apache License 2.0. See [`LICENSE`](LICENSE) and [`NOTICE`](NOTICE).
