//! The agent runner contract (scripture/cli/agent/README.md).

pub mod claude;
pub mod command;
pub mod print;
pub mod report;

use std::path::PathBuf;
use std::time::Duration;

use scripture_core::config::{AgentConfig, RunnerKind};

pub use report::AgentReport;

use crate::env::Env;
use crate::rundir::RunDir;

pub struct AgentRequest<'a> {
    pub workdir: PathBuf,
    pub prompt: String,
    pub rules: String,
    pub run: &'a RunDir,
    /// 1-based invocation number within the run (fresh file names per attempt).
    pub attempt: u32,
    pub env: Env,
    pub timeout: Duration,
    pub verify_commands: Vec<String>,
    /// Absolute paths the agent must not write (spec root, protected paths).
    pub deny_write: Vec<String>,
}

#[derive(Debug, Clone)]
pub enum AgentEvent {
    ToolUse { name: String, summary: String },
    Text(String),
}

#[derive(Debug, Clone, Default)]
pub struct AgentOutcome {
    pub success: bool,
    pub summary: Option<String>,
    pub report: Option<AgentReport>,
    pub turns: Option<u32>,
    pub cost_usd: Option<f64>,
    pub error: Option<String>,
}

pub trait AgentRunner {
    fn name(&self) -> &'static str;
    /// Fails fast if the runner can't work (binary missing, bad config).
    fn preflight(&self) -> anyhow::Result<()>;
    /// How the prompt should ask for the report.
    fn report_hint(&self, run: &RunDir, attempt: u32) -> scripture_core::plan::ReportHint;
    fn run(
        &self,
        req: &AgentRequest<'_>,
        events: &mut dyn FnMut(AgentEvent),
    ) -> anyhow::Result<AgentOutcome>;
}

pub fn runner_for(cfg: &AgentConfig, kind: RunnerKind) -> Box<dyn AgentRunner> {
    match kind {
        RunnerKind::Claude => Box::new(claude::ClaudeRunner::new(cfg.claude.clone())),
        RunnerKind::Command => Box::new(command::CommandRunner::new(cfg.command.clone())),
        RunnerKind::Print => Box::new(print::PrintRunner),
    }
}

/// Resolves a program name on PATH (or returns it if it contains a separator).
pub fn which(program: &str) -> Option<PathBuf> {
    let p = std::path::Path::new(program);
    if p.components().count() > 1 {
        return p.is_file().then(|| p.to_path_buf());
    }
    let path = std::env::var_os("PATH")?;
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or(".EXE;.CMD;.BAT".into())
            .split(';')
            .map(|s| s.to_lowercase())
            .collect()
    } else {
        vec![String::new()]
    };
    std::env::split_paths(&path).find_map(|dir| {
        exts.iter()
            .map(|e| dir.join(format!("{program}{e}")))
            .find(|c| c.is_file())
    })
}
