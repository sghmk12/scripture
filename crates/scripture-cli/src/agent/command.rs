//! Runs any CLI agent from an argv template (scripture/cli/agent/command-runner.md).

use std::ffi::OsString;

use scripture_core::config::CommandConfig;
use scripture_core::plan::ReportHint;

use super::{AgentEvent, AgentOutcome, AgentRequest, AgentRunner, report, which};
use crate::exit::{USAGE, fail};
use crate::process::{self, Spawn};
use crate::rundir::RunDir;

pub struct CommandRunner {
    cfg: CommandConfig,
}

impl CommandRunner {
    pub fn new(cfg: CommandConfig) -> Self {
        CommandRunner { cfg }
    }
}

fn report_name(attempt: u32) -> String {
    format!("report-{attempt}.json")
}

impl AgentRunner for CommandRunner {
    fn name(&self) -> &'static str {
        "command"
    }

    fn preflight(&self) -> anyhow::Result<()> {
        let Some(program) = self.cfg.argv.first() else {
            return Err(fail(
                USAGE,
                "agent.command.argv is empty; e.g. argv = [\"aider\", \"--yes\", \"--message-file\", \"{prompt_file}\"]",
            ));
        };
        if which(program).is_none() {
            return Err(fail(
                USAGE,
                format!("agent command `{program}` was not found on PATH"),
            ));
        }
        Ok(())
    }

    fn report_hint(&self, run: &RunDir, attempt: u32) -> ReportHint {
        ReportHint::File(run.file(&report_name(attempt)).display().to_string())
    }

    fn run(
        &self,
        req: &AgentRequest<'_>,
        events: &mut dyn FnMut(AgentEvent),
    ) -> anyhow::Result<AgentOutcome> {
        let prompt_file = req
            .run
            .write_new(&format!("prompt-{}.md", req.attempt), req.prompt.as_bytes())?;
        let system_file = req
            .run
            .write_new(&format!("rules-{}.md", req.attempt), req.rules.as_bytes())?;
        let report_file = req.run.file(&report_name(req.attempt));
        let mut transcript = req
            .run
            .create_file(&format!("transcript-{}.log", req.attempt))?;
        let subst = |a: &str| -> OsString {
            a.replace("{prompt_file}", &prompt_file.display().to_string())
                .replace("{system_file}", &system_file.display().to_string())
                .replace("{report_file}", &report_file.display().to_string())
                .replace("{workdir}", &req.workdir.display().to_string())
                .replace("{run_dir}", &req.run.path.display().to_string())
                .into()
        };
        let program = subst(&self.cfg.argv[0]);
        let args: Vec<OsString> = self.cfg.argv[1..].iter().map(|a| subst(a)).collect();
        let stdin = self
            .cfg
            .stdin
            .then(|| format!("{}\n\n{}", req.rules, req.prompt).into_bytes());
        let mut last_line = String::new();
        let events = std::cell::RefCell::new(events);
        let result = process::run(
            Spawn {
                program: &program,
                args,
                cwd: &req.workdir,
                env: &req.env,
                stdin,
                timeout: req.timeout,
            },
            &mut |l| {
                use std::io::Write;
                let _ = writeln!(transcript, "{l}");
                if !l.trim().is_empty() {
                    last_line = l.to_string();
                }
                (events.borrow_mut())(AgentEvent::Text(l.to_string()));
            },
            &mut |l| (events.borrow_mut())(AgentEvent::Text(l.to_string())),
        )?;
        let report = report::read_file(&report_file);
        let success = result.success();
        Ok(AgentOutcome {
            success,
            summary: report
                .as_ref()
                .map(|r| r.summary.clone())
                .filter(|s| !s.is_empty())
                .or(Some(last_line)),
            report,
            turns: None,
            cost_usd: None,
            error: (!success).then(|| format!("agent command {}", result.describe())),
        })
    }
}
