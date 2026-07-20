//! Bounded child-process helpers for invoking retained probes.

use std::ffi::OsStr;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::time::timeout;

const DEFAULT_OUTPUT_CAP: usize = 64 * 1024;

/// Captured bounded command result.
#[derive(Debug, Clone)]
pub struct BoundedCommand {
    pub program: String,
    pub args: Vec<String>,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

/// Failure for a bounded command invocation.
#[derive(Debug)]
pub struct CommandFailure {
    pub result: Box<BoundedCommand>,
    pub reason: String,
}

impl std::fmt::Display for CommandFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{reason}\nprogram={program}\nargs={args:?}\nexit={exit:?}\ntimed_out={timed_out}\nstdout:\n{stdout}\nstderr:\n{stderr}",
            reason = self.reason,
            program = self.result.program,
            args = self.result.args,
            exit = self.result.exit_code,
            timed_out = self.result.timed_out,
            stdout = self.result.stdout,
            stderr = self.result.stderr,
        )
    }
}

impl std::error::Error for CommandFailure {}

/// Run `program` with `args` using an argument array (no shell).
pub async fn run_bounded_command(
    program: impl AsRef<OsStr>,
    args: &[&str],
    envs: &[(&str, &str)],
    cwd: Option<&Path>,
    wait: Duration,
) -> Result<BoundedCommand> {
    let program_display = program.as_ref().to_string_lossy().into_owned();
    let args_owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();

    let mut cmd = Command::new(program.as_ref());
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for (key, value) in envs {
        cmd.env(key, value);
    }
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }

    let mut child = cmd
        .spawn()
        .with_context(|| format!("spawn `{program_display}`"))?;

    let mut stdout_pipe = child.stdout.take().context("capture stdout")?;
    let mut stderr_pipe = child.stderr.take().context("capture stderr")?;

    let stdout_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        let mut chunk = [0_u8; 4096];
        loop {
            let n = stdout_pipe.read(&mut chunk).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            let remaining = DEFAULT_OUTPUT_CAP.saturating_sub(buf.len());
            if remaining == 0 {
                // Drain without retaining.
                continue;
            }
            buf.extend_from_slice(&chunk[..n.min(remaining)]);
        }
        buf
    });
    let stderr_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        let mut chunk = [0_u8; 4096];
        loop {
            let n = stderr_pipe.read(&mut chunk).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            let remaining = DEFAULT_OUTPUT_CAP.saturating_sub(buf.len());
            if remaining == 0 {
                continue;
            }
            buf.extend_from_slice(&chunk[..n.min(remaining)]);
        }
        buf
    });

    let wait_result = timeout(wait, child.wait()).await;
    let (timed_out, status) = match wait_result {
        Ok(Ok(status)) => (false, Some(status)),
        Ok(Err(err)) => {
            let _ = child.start_kill();
            bail!("wait for `{program_display}` failed: {err}");
        }
        Err(_) => {
            let _ = child.start_kill();
            let _ = child.wait().await;
            (true, None)
        }
    };

    let stdout = String::from_utf8_lossy(&stdout_task.await.unwrap_or_default()).into_owned();
    let stderr = String::from_utf8_lossy(&stderr_task.await.unwrap_or_default()).into_owned();

    Ok(BoundedCommand {
        program: program_display,
        args: args_owned,
        exit_code: status.and_then(|s| s.code()),
        stdout: redact_secrets(&stdout),
        stderr: redact_secrets(&stderr),
        timed_out,
    })
}

/// Require success and that stdout/stderr contain `pass_marker`.
pub fn require_pass(
    result: BoundedCommand,
    pass_marker: &str,
) -> Result<BoundedCommand, CommandFailure> {
    if result.timed_out {
        return Err(CommandFailure {
            reason: "command timed out".to_owned(),
            result: Box::new(result),
        });
    }
    if result.exit_code != Some(0) {
        return Err(CommandFailure {
            reason: format!("non-zero exit {:?}", result.exit_code),
            result: Box::new(result),
        });
    }
    let combined = format!("{}\n{}", result.stdout, result.stderr);
    if !combined.contains(pass_marker) {
        return Err(CommandFailure {
            reason: format!("missing PASS marker `{pass_marker}`"),
            result: Box::new(result),
        });
    }
    Ok(result)
}

/// Redact credentials and bearer-like tokens from captured output.
pub fn redact_secrets(text: &str) -> String {
    let mut out = text.to_owned();
    // postgres://user:pass@host → postgres://***@host
    if let Some(start) = out.find("postgres://")
        && let Some(at) = out[start..].find('@')
    {
        let abs_at = start + at;
        if let Some(scheme_end) = out[start..abs_at].find("://") {
            let creds_start = start + scheme_end + 3;
            out.replace_range(creds_start..abs_at, "***");
        }
    }
    // Crude token redaction for long JWT-looking segments.
    for token in extract_jwt_like(&out) {
        out = out.replace(&token, "[REDACTED_TOKEN]");
    }
    out
}

fn extract_jwt_like(text: &str) -> Vec<String> {
    text.split_whitespace()
        .filter(|part| {
            let dots = part.chars().filter(|c| *c == '.').count();
            dots == 2 && part.len() > 40
        })
        .map(str::to_owned)
        .collect()
}

/// Ensure a directory exists (used for dedicated `CARGO_TARGET_DIR`).
pub async fn ensure_dir(path: &Path) -> Result<()> {
    tokio::fs::create_dir_all(path)
        .await
        .with_context(|| format!("create {}", path.display()))?;
    Ok(())
}
