//! Verification commands (sync model §7.5).

use std::ffi::OsStr;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::env::Env;
use crate::process::{self, Spawn};

const TAIL_LINES: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandResult {
    pub command: String,
    pub success: bool,
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
    #[serde(skip, default)]
    pub output_tail: String,
    pub timed_out: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VerifyResult {
    pub results: Vec<CommandResult>,
    pub configured: bool,
}

impl VerifyResult {
    pub fn passed(&self) -> bool {
        self.results.iter().all(|r| r.success)
    }

    pub fn first_failure(&self) -> Option<&CommandResult> {
        self.results.iter().find(|r| !r.success)
    }
}

/// Runs `commands` in order through the platform shell, stopping at the first failure.
pub fn run(
    commands: &[String],
    workdir: &Path,
    env: &Env,
    timeout: Duration,
    log: &mut dyn Write,
) -> VerifyResult {
    let mut out = VerifyResult {
        results: Vec::new(),
        configured: !commands.is_empty(),
    };
    for cmd in commands {
        let _ = writeln!(log, "$ {cmd}");
        let (program, args): (&str, Vec<std::ffi::OsString>) = if cfg!(windows) {
            ("cmd", vec!["/C".into(), cmd.into()])
        } else {
            ("sh", vec!["-c".into(), cmd.into()])
        };
        // Lines stream straight into the log and a bounded tail, in arrival order;
        // nothing else is kept, so a chatty command can't exhaust memory.
        let sink = std::cell::RefCell::new((&mut *log, std::collections::VecDeque::new()));
        let push = |l: &str| {
            let mut s = sink.borrow_mut();
            let (log, tail) = &mut *s;
            let _ = writeln!(log, "{l}");
            if tail.len() == TAIL_LINES {
                tail.pop_front();
            }
            tail.push_back(l.to_string());
        };
        let r = process::run(
            Spawn {
                program: OsStr::new(program),
                args,
                cwd: workdir,
                env,
                stdin: None,
                timeout,
            },
            &mut |l| push(l),
            &mut |l| push(l),
        );
        let (_, tail) = sink.into_inner();
        let result = match r {
            Ok(r) => CommandResult {
                command: cmd.clone(),
                success: r.success(),
                exit_code: r.status.and_then(|s| s.code()),
                duration_ms: r.duration.as_millis() as u64,
                output_tail: tail.iter().cloned().collect::<Vec<_>>().join("\n"),
                timed_out: r.timed_out,
            },
            Err(e) => CommandResult {
                command: cmd.clone(),
                success: false,
                exit_code: None,
                duration_ms: 0,
                output_tail: format!("could not run: {e}"),
                timed_out: false,
            },
        };
        let ok = result.success;
        let _ = writeln!(
            log,
            "# {} ({} ms)\n",
            if ok { "ok" } else { "FAILED" },
            result.duration_ms
        );
        out.results.push(result);
        if !ok {
            break;
        }
    }
    out
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn stops_at_first_failure() {
        let env = Env {
            vars: vec![("PATH".into(), std::env::var_os("PATH").unwrap())],
        };
        let mut log = Vec::new();
        let r = run(
            &["true".into(), "echo bad; false".into(), "true".into()],
            &std::env::temp_dir(),
            &env,
            Duration::from_secs(10),
            &mut log,
        );
        assert_eq!(r.results.len(), 2);
        assert!(!r.passed());
        assert_eq!(r.first_failure().unwrap().command, "echo bad; false");
        assert_eq!(r.first_failure().unwrap().output_tail, "bad");
        assert!(String::from_utf8(log).unwrap().contains("$ true"));
    }

    #[test]
    fn empty_passes() {
        let r = run(
            &[],
            &std::env::temp_dir(),
            &Env::default(),
            Duration::from_secs(1),
            &mut Vec::new(),
        );
        assert!(r.passed() && !r.configured);
    }
}
