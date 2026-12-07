//! Run `curl` without putting secrets on its command line.
//!
//! Any local process can read another process's command line, so API keys and bot
//! tokens must never be passed as `curl` arguments. Secret options (headers, URLs that
//! embed a token, request bodies sent next to them) are written instead as a curl config
//! file on the child's stdin, read by `curl -K -`.

use std::io::Write;
use std::process::{Command, Output, Stdio};

/// The two arguments that make curl read a config file from stdin.
pub const CURL_STDIN_CONFIG_ARGS: [&str; 2] = ["-K", "-"];

/// Quote a value for a curl config file (`"..."` with `\\`, `\"`, `\n`, `\r`, `\t` escapes).
pub fn curl_config_quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// One config line: `option = "value"` followed by a newline.
pub fn curl_config_line(option: &str, value: &str) -> String {
    format!("{} = {}\n", option, curl_config_quote(value))
}

/// Spawn `curl <argv>`, write `config` to its stdin, close stdin and collect the output.
/// `argv` must already contain [`CURL_STDIN_CONFIG_ARGS`].
pub fn run_curl_with_stdin_config(argv: &[String], config: &str) -> std::io::Result<Output> {
    let mut child = Command::new("curl")
        .args(argv)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        // curl reads the whole config before any transfer, so a full write cannot deadlock.
        let _ = stdin.write_all(config.as_bytes());
    }
    child.wait_with_output()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_escapes_specials() {
        assert_eq!(curl_config_quote(r#"a"b\c"#), r#""a\"b\\c""#);
        assert_eq!(curl_config_quote("x\ny\rz\t"), r#""x\ny\rz\t""#);
        assert_eq!(
            curl_config_line("header", "Authorization: Bearer t"),
            "header = \"Authorization: Bearer t\"\n"
        );
    }
}
