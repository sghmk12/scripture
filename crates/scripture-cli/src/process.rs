//! Spawning agent and verification processes with bounded lifetime and output
//! (scripture/cli/process.md).

use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
#[cfg(unix)]
use std::sync::atomic::AtomicI32;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::env::Env;

static INTERRUPTED: AtomicBool = AtomicBool::new(false);
/// The signal that interrupted us (Unix; Windows only has the flag).
#[cfg(unix)]
static SIGNAL: AtomicI32 = AtomicI32::new(0);

/// After the child exits, wait at most this long for its pipes to close.
const DRAIN: Duration = Duration::from_secs(5);
/// Grace period between SIGTERM and SIGKILL.
const GRACE: Duration = Duration::from_secs(10);
/// How long the wait loop blocks on output while a pipe is open.
const POLL: Duration = Duration::from_millis(100);
/// How long the wait loop sleeps between exit checks once both pipes have closed.
const IDLE_POLL: Duration = Duration::from_millis(50);
/// The longest line passed on; the rest of a longer line is dropped as it is read,
/// never buffered. Large enough for a stream-json `result` event carrying the agent's
/// report.
const MAX_LINE: usize = 1 << 20;
/// Lines in flight between the pipe readers and the caller. A full channel blocks the
/// reader, and so the child, until the caller catches up.
const CHANNEL_LINES: usize = 16;

#[cfg(test)]
thread_local! {
    /// Wait-loop iterations on this thread (busy-loop regression test).
    static POLLS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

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

/// Sends the line in `buf` (marking a truncation) and clears it. False once the
/// receiver is gone.
fn send_line(
    tx: &mpsc::SyncSender<Line>,
    err: bool,
    buf: &mut Vec<u8>,
    dropped: &mut usize,
) -> bool {
    let mut line = String::from_utf8_lossy(buf)
        .trim_end_matches('\r')
        .to_string();
    if *dropped > 0 {
        line.push_str(&format!(" … [{dropped} more bytes truncated]"));
    }
    buf.clear();
    *dropped = 0;
    tx.send(if err {
        Line::Err(line)
    } else {
        Line::Out(line)
    })
    .is_ok()
}

/// Reads `r` line by line on a thread. Lines longer than [`MAX_LINE`] are truncated
/// while reading, so neither a huge line nor a flood of lines grows memory unboundedly.
fn pump<R: Read + Send + 'static>(r: R, tx: mpsc::SyncSender<Line>, err: bool) {
    std::thread::spawn(move || {
        let mut reader = BufReader::with_capacity(64 * 1024, r);
        let mut buf = Vec::new();
        let mut dropped = 0usize;
        loop {
            let chunk = match reader.fill_buf() {
                Ok([]) => break,
                Ok(chunk) => chunk,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            let (part, used, eol) = match chunk.iter().position(|&b| b == b'\n') {
                Some(i) => (&chunk[..i], i + 1, true),
                None => (chunk, chunk.len(), false),
            };
            let keep = part.len().min(MAX_LINE - buf.len());
            buf.extend_from_slice(&part[..keep]);
            dropped += part.len() - keep;
            reader.consume(used);
            if eol && !send_line(&tx, err, &mut buf, &mut dropped) {
                return;
            }
        }
        if !buf.is_empty() || dropped > 0 {
            send_line(&tx, err, &mut buf, &mut dropped);
        }
    });
}

/// Children of live [`run`] calls. On Linux the reaper never touches these; holding
/// the lock across `spawn` keeps a fresh child from looking like an orphan.
#[cfg(unix)]
static CHILDREN: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

#[cfg(unix)]
fn children() -> std::sync::MutexGuard<'static, Vec<u32>> {
    CHILDREN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Removes a child from [`CHILDREN`] however `run` returns.
#[cfg(unix)]
struct Registered(u32);

#[cfg(unix)]
impl Drop for Registered {
    fn drop(&mut self) {
        let mut list = children();
        if let Some(i) = list.iter().position(|&p| p == self.0) {
            list.swap_remove(i);
        }
    }
}

/// (ppid, pgrp) from the contents of `/proc/<pid>/stat`. The command name may hold
/// spaces and parentheses, so fields are counted from the last `)`.
#[cfg(unix)]
fn parse_stat(stat: &[u8]) -> Option<(libc::pid_t, libc::pid_t)> {
    let close = stat.iter().rposition(|&b| b == b')')?;
    let rest = std::str::from_utf8(&stat[close + 1..]).ok()?;
    let mut fields = rest.split_ascii_whitespace();
    fields.next()?; // state
    Some((fields.next()?.parse().ok()?, fields.next()?.parse().ok()?))
}

/// Our children outside our own process group, from `/proc` (empty without it). Ones
/// that share our group were spawned by us directly, never by an agent.
#[cfg(unix)]
fn adopted_children() -> Vec<libc::pid_t> {
    let me = std::process::id() as libc::pid_t;
    // SAFETY: getpgrp has no preconditions.
    let group = unsafe { libc::getpgrp() };
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    dir.flatten()
        .filter_map(|e| {
            let pid: libc::pid_t = e.file_name().to_str()?.parse().ok()?;
            let (ppid, pgrp) = parse_stat(&std::fs::read(e.path().join("stat")).ok()?)?;
            (ppid == me && pgrp != group).then_some(pid)
        })
        .collect()
}

/// As a child subreaper (Linux), we adopt whatever the child left behind outside its
/// process group (`setsid` daemons) once their parent exits. Kills and reaps those that
/// appeared during this run: not in `before`, and not another live `run`'s child.
/// Bounded and best effort.
#[cfg(unix)]
fn reap_orphans(group: libc::pid_t, before: &[libc::pid_t]) {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        // While the child's group still has members, more orphans may be on the way.
        // SAFETY: signal 0 only checks for existence.
        let group_alive = unsafe { libc::kill(-group, 0) } == 0;
        let orphans: Vec<libc::pid_t> = {
            let live = children();
            adopted_children()
                .into_iter()
                .filter(|p| !before.contains(p) && !live.contains(&(*p as u32)))
                .collect()
        };
        for &pid in &orphans {
            // SAFETY: `pid` is our own unreaped child, so it can't have been reused.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        for &pid in &orphans {
            reap(pid, deadline);
        }
        if (!group_alive && orphans.is_empty()) || Instant::now() >= deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(unix)]
fn reap(pid: libc::pid_t, deadline: Instant) {
    loop {
        let mut status = 0;
        // SAFETY: `status` is a valid out-pointer.
        let r = unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) };
        // `pid` once reaped, -1 when it isn't (or no longer) our child.
        if r != 0 || Instant::now() >= deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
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
    #[cfg(unix)]
    let (mut child, _registered, before) = {
        let mut live = children();
        let before = if cfg!(target_os = "linux") {
            adopted_children()
        } else {
            Vec::new()
        };
        let child = cmd.spawn()?;
        live.push(child.id());
        let registered = Registered(child.id());
        (child, registered, before)
    };
    #[cfg(not(unix))]
    let mut child = cmd.spawn()?;
    if let Some(input) = spec.stdin {
        let mut stdin = child.stdin.take().expect("piped stdin");
        std::thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
    }
    let (tx, rx) = mpsc::sync_channel(CHANNEL_LINES);
    pump(
        child.stdout.take().expect("piped stdout"),
        tx.clone(),
        false,
    );
    pump(child.stderr.take().expect("piped stderr"), tx, true);

    let deadline = start + spec.timeout;
    let mut timed_out = false;
    let mut was_interrupted = false;
    let mut pipes_open = true;
    let mut dispatch = |line: Line| match line {
        Line::Out(l) => on_stdout(&l),
        Line::Err(l) => on_stderr(&l),
    };
    let status = loop {
        #[cfg(test)]
        POLLS.with(|p| p.set(p.get() + 1));
        if pipes_open {
            match rx.recv_timeout(POLL) {
                Ok(line) => dispatch(line),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => pipes_open = false,
            }
        } else {
            // Both pipes closed but the child still runs: poll, don't spin.
            std::thread::sleep(IDLE_POLL);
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
    // Kill anything left in the process group (daemonised leftovers), and on Linux
    // whatever escaped it and was reparented to us.
    kill_group(&child, true);
    #[cfg(unix)]
    if cfg!(target_os = "linux") {
        reap_orphans(child.id() as libc::pid_t, &before);
    }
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
    fn closed_pipes_do_not_make_the_wait_loop_spin() {
        POLLS.with(|p| p.set(0));
        let start = Instant::now();
        let (r, out, err) = sh("exec >&- 2>&-; sleep 1", Duration::from_secs(10));
        let elapsed = start.elapsed();
        let polls = POLLS.with(|p| p.get());
        assert!(r.success(), "{}", r.describe());
        assert!(out.is_empty() && err.is_empty());
        assert!(
            elapsed >= Duration::from_millis(900) && elapsed < Duration::from_secs(5),
            "{elapsed:?}"
        );
        // ~1 s at one poll per 50 ms; a spinning loop runs millions of times.
        assert!(polls < 100, "{polls} wait-loop iterations");
    }

    #[test]
    fn a_huge_line_is_capped_while_reading() {
        let (r, out, _) = sh(
            "head -c 3000000 /dev/zero | tr '\\0' a; echo; echo after; printf tail",
            Duration::from_secs(30),
        );
        assert!(r.success(), "{}", r.describe());
        assert_eq!(
            out.len(),
            3,
            "{:?}",
            out.iter().map(String::len).collect::<Vec<_>>()
        );
        assert!(out[0].len() < MAX_LINE + 100, "{}", out[0].len());
        assert!(out[0].starts_with(&"a".repeat(MAX_LINE)));
        assert!(
            out[0].ends_with(&format!("[{} more bytes truncated]", 3_000_000 - MAX_LINE)),
            "{}",
            &out[0][MAX_LINE..]
        );
        assert_eq!(out[1..], ["after", "tail"]);
    }

    #[test]
    fn a_flood_of_lines_arrives_complete_and_in_order() {
        let (r, out, _) = sh("seq 1 100000", Duration::from_secs(30));
        assert!(r.success(), "{}", r.describe());
        assert_eq!(out.len(), 100_000);
        assert!(
            out.iter()
                .enumerate()
                .all(|(i, l)| *l == (i + 1).to_string())
        );
    }

    #[test]
    fn proc_stat_fields_are_read_after_the_command_name() {
        assert_eq!(
            parse_stat(b"4242 (a) (b c) S 17 4242 4242 0 -1 4194560"),
            Some((17, 4242))
        );
        assert_eq!(parse_stat(b"garbage"), None);
    }

    /// As a subreaper, a `setsid` daemon the child leaves behind is ours to kill.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_setsid_daemon_is_killed_and_reaped() {
        // SAFETY: plain prctl call; it only changes who adopts orphans.
        unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) };
        let dir = tempfile::tempdir().unwrap();
        let pidfile = dir.path().join("pid");
        let script = format!(
            "setsid sh -c 'echo $$ > \"{}\"; exec sleep 30' </dev/null >/dev/null 2>&1 & sleep 1",
            pidfile.display()
        );
        let (r, _, _) = sh(&script, Duration::from_secs(20));
        assert!(r.success(), "{}", r.describe());
        let Ok(pid) = std::fs::read_to_string(&pidfile) else {
            eprintln!("skipping: setsid is unavailable");
            return;
        };
        let pid: libc::pid_t = pid.trim().parse().unwrap();
        // SAFETY: signal 0 only checks for existence.
        let alive = unsafe { libc::kill(pid, 0) } == 0;
        assert!(!alive, "the setsid daemon {pid} survived");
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
