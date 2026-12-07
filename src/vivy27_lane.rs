//! Vivy 27B lane: locked. That model runs dense, and dense inference is for experiments only: it
//! must not serve Vivy_OPC until the owner approves suitable hardware. The previous core/temporary
//! task implementation is in git history (commit `ffcff2c`).

use std::path::Path;

/// TCP port of the experiment-only dense server; the daemon bridge refuses it.
pub const DENSE_EXPERIMENT_PORT: u16 = 18027;

/// `--vivy27` always fails.
pub fn run_cli(_args: &[String], _workspace_root: &Path) -> Result<(), String> {
    Err("locked: dense inference is experiment-only and not allowed for Vivy_OPC".to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn dense_lane_is_locked() {
        let args = ["--vivy27".to_string(), "--core".to_string(), "x".to_string()];
        assert!(super::run_cli(&args, std::path::Path::new(".")).is_err());
    }
}
