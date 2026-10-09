//! Spawning agent and verification processes with bounded lifetime and output
//! (scripture/cli/process.md).

use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::env::Env;

static INTERRUPTED: AtomicBool = AtomicBool::new(false);
static SIGNAL: AtomicI32 = AtomicI32::new(0);

/// After the child exits, wait at most this long for its pipes to close.
const DRAIN: Duration = Duration::from_secs(5);
/// Grace period between SIGTERM and SIGKILL.
const GRACE: Duration = Duration::from_secs(10);

#[cfg(unix)]
extern "C" fn on_signal(sig: libc::c_int) {
    SIGNAL.store(sig, Ordering::SeqCst);
    INTERRUPTED.store(true, Ordering::SeqCst);
}

/// Installs SIGINT/SIGTERM handlers that set a flag (children run in their own process
/// groups, so we forward the signal ourselves). On Linux, also becomes a child
/// subreaper so orphaned grandchildren are reparented to us and can be reaped.
pub fn install_signal_handlers() {
    #[cfg(unix)]
    unsafe {
        let handler = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
        libc::signal(libc::SIGINT, handler);
        libc::signal(libc::SIGTERM, handler);
    }
    #[cfg(target_os = "linux")]
    unsafe {
        libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0);
    }
}

pub fn interrupted() -> bool {
    INTERRUPTED.load(Ordering::SeqCst)
}

/// The exit code to use after an interrupt (130 for SIGINT, 143 for SIGTERM).
pub fn interrupt_code() -> u8 {
    #[cfg(unix)]
    if SIGNAL.load(Ordering::SeqCst) == libc::SIGTERM {
        return 143;
    }
    130
}

pub struct Spawn<'a> {
    pub program: &'a OsStr,
    pub args: Vec<OsString>,
    pub cwd: &'a Path,
    pub env: &'a Env,
    pub stdin: Option<Vec<u8>>,
    pub timeout: Duration,
}

#[derive(Debug, Clone)]
pub struct ProcessResult {
    pub status: Option<ExitStatus>,
    pub timed_out: bool,
    pub interrupted: bool,
    pub duration: Duration,
}

impl ProcessResult {
    pub fn success(&self) -> bool {
        !self.timed_out && !self.interrupted && self.status.is_some_and(|s| s.success())
    }

    pub fn describe(&self) -> String {
        if self.timed_out {
            "timed out".into()
        } else if self.interrupted {
            "interrupted".into()
        } else {
            match self.status.and_then(|s| s.code()) {
                Some(c) => format!("exit code {c}"),
                None => "terminated by a signal".into(),
            }
        }
    }
}

enum Line {
    Out(String),
    Err(String),
}

fn pump<R: Read + Send + 'static>(r: R, tx: mpsc::Sender<Line>, err: bool) {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(r);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let line = String::from_utf8_lossy(&buf)
                        .trim_end_matches(['\n', '\r'])
                        .to_string();
                    let msg = if err {
                        Line::Err(line)
                    } else {
                        Line::Out(line)
                    };
                    if tx.send(msg).is_err() {
                        break;
                    }
                }
            }
        }
    });
}

/// Runs a process to completion (or timeout/interrupt), streaming output lines.
pub fn run(
    spec: Spawn<'_>,
    on_stdout: &mut dyn FnMut(&str),
    on_stderr: &mut dyn FnMut(&str),
) -> std::io::Result<ProcessResult> {
    let start = Instant::now();
    let mut cmd = Command::new(spec.program);
    cmd.args(&spec.args)
        .current_dir(spec.cwd)
        .env_clear()
        .envs(spec.env.vars.iter().map(|(k, v)| (k, v)))
        .stdin(if spec.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn()?;
    if let Some(input) = spec.stdin {
        let mut stdin = child.stdin.take().expect("piped stdin");
        std::thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
    }
    let (tx, rx) = mpsc::channel();
    pump(
        child.stdout.take().expect("piped stdout"),
        tx.clone(),
        false,
    );
    pump(child.stderr.take().expect("piped stderr"), tx, true);

    let deadline = start + spec.timeout;
    let mut timed_out = false;
    let mut was_interrupted = false;
    let mut dispatch = |line: Line| match line {
        Line::Out(l) => on_stdout(&l),
        Line::Err(l) => on_stderr(&l),
    };
    let status = loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => dispatch(line),
            Err(mpsc::RecvTimeoutError::Timeout) | Err(mpsc::RecvTimeoutError::Disconnected) => {}
        }
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if Instant::now() >= deadline {
            timed_out = true;
            break terminate(&mut child);
        }
        if interrupted() {
            was_interrupted = true;
            break terminate(&mut child);
        }
    };
    // Kill anything left in the process group (daemonised leftovers).
    kill_group(&child, true);
    let drain_until = Instant::now() + DRAIN;
    while let Some(left) = drain_until.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left.min(Duration::from_millis(200))) {
            Ok(line) => dispatch(line),
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    Ok(ProcessResult {
        status,
        timed_out,
        interrupted: was_interrupted,
        duration: start.elapsed(),
    })
}

/// SIGTERM the process group, wait up to GRACE, then SIGKILL.
fn terminate(child: &mut Child) -> Option<ExitStatus> {
    kill_group(child, false);
    let until = Instant::now() + GRACE;
    while Instant::now() < until {
        if let Ok(Some(s)) = child.try_wait() {
            return Some(s);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    kill_group(child, true);
    let _ = child.kill();
    child.wait().ok()
}

fn kill_group(child: &Child, hard: bool) {
    #[cfg(unix)]
    unsafe {
        let pgid = child.id() as libc::pid_t;
        libc::kill(-pgid, if hard { libc::SIGKILL } else { libc::SIGTERM });
    }
    #[cfg(windows)]
    {
        let _ = hard;
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn env() -> Env {
        Env {
            vars: vec![("PATH".into(), std::env::var_os("PATH").unwrap_or_default())],
        }
    }

    fn sh(script: &str, timeout: Duration) -> (ProcessResult, Vec<String>, Vec<String>) {
        let env = env();
        let dir = std::env::temp_dir();
        let mut out = Vec::new();
        let mut err = Vec::new();
        let r = run(
            Spawn {
                program: OsStr::new("sh"),
                args: vec!["-c".into(), script.into()],
                cwd: &dir,
                env: &env,
                stdin: Some(b"from-stdin\n".to_vec()),
                timeout,
            },
            &mut |l| out.push(l.to_string()),
            &mut |l| err.push(l.to_string()),
        )
        .unwrap();
        (r, out, err)
    }

    #[test]
    fn captures_output_and_status() {
        let (r, out, err) = sh(
            "read x; echo \"got $x\"; echo oops >&2; exit 3",
            Duration::from_secs(10),
        );
        assert_eq!(out, ["got from-stdin"]);
        assert_eq!(err, ["oops"]);
        assert_eq!(r.status.unwrap().code(), Some(3));
        assert!(!r.success());
    }

    #[test]
    fn env_is_exactly_what_we_pass() {
        let (_, out, _) = sh("env | grep -c . ", Duration::from_secs(10));
        // PATH, plus whatever sh itself sets (PWD, SHLVL, _); nothing from our environment.
        let n: usize = out[0].trim().parse().unwrap();
        assert!(n <= 4, "{n} variables");
    }

    #[test]
    fn times_out_and_kills_the_group() {
        let start = Instant::now();
        let (r, _, _) = sh(
            "trap '' TERM; sleep 30 & sleep 30; wait",
            Duration::from_millis(300),
        );
        assert!(r.timed_out);
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "{:?}",
            start.elapsed()
        );
    }

    #[test]
    fn a_daemonised_grandchild_holding_stdout_does_not_hang() {
        let start = Instant::now();
        let (r, out, _) = sh("(sleep 30 &) ; echo done", Duration::from_secs(10));
        assert!(r.success());
        assert_eq!(out, ["done"]);
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "{:?}",
            start.elapsed()
        );
    }
}
