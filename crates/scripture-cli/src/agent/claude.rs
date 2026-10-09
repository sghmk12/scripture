//! Claude Code headless runner with a Scripture-generated, hardened configuration
//! (scripture/cli/agent/claude-runner.md).

use std::ffi::OsString;
use std::io::Write;

use scripture_core::config::{ClaudeConfig, Sandbox, Toggle3};
use scripture_core::plan::{REPORT_SCHEMA, ReportHint};
use serde_json::{Value, json};

use super::{AgentEvent, AgentOutcome, AgentRequest, AgentRunner, report, which};
use crate::exit::{USAGE, fail};
use crate::process::{self, Spawn};
use crate::rundir::RunDir;

/// `--permission-prompts` arrived in 2.1.259.
pub const MIN_VERSION: (u32, u32, u32) = (2, 1, 259);
pub const UNSAFE_ENV: &str = "SCRIPTURE_ALLOW_UNSAFE_AGENT_CONFIG";

pub struct ClaudeRunner {
    cfg: ClaudeConfig,
}

impl ClaudeRunner {
    pub fn new(cfg: ClaudeConfig) -> Self {
        ClaudeRunner { cfg }
    }
}

fn unsafe_allowed() -> bool {
    std::env::var(UNSAFE_ENV).is_ok_and(|v| v == "1")
}

/// Validates `extra_args` against the allowlist and `permission_mode` (T11).
pub fn check_config(cfg: &ClaudeConfig) -> anyhow::Result<()> {
    if unsafe_allowed() {
        return Ok(());
    }
    if !["dontAsk", "acceptEdits", "default", "plan"].contains(&cfg.permission_mode.as_str()) {
        return Err(fail(
            USAGE,
            format!(
                "agent.claude.permission_mode = {:?} is not allowed (set {UNSAFE_ENV}=1 to override)",
                cfg.permission_mode
            ),
        ));
    }
    let mut it = cfg.extra_args.iter();
    while let Some(arg) = it.next() {
        let name = arg.split('=').next().unwrap_or(arg);
        match name {
            "--model" | "--fallback-model" => {
                if !arg.contains('=') {
                    it.next();
                }
            }
            "--debug" => {}
            other => {
                return Err(fail(
                    USAGE,
                    format!(
                        "agent.claude.extra_args may not contain `{other}` (allowed: --model, --fallback-model, --debug; set {UNSAFE_ENV}=1 to override)"
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// Parses `claude --version` output such as `2.1.295 (Claude Code)`.
pub fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
    let v = text.split_whitespace().next()?;
    let mut p = v.split('.').map(|x| x.parse::<u32>().ok());
    Some((p.next()??, p.next()??, p.next()??))
}

/// The settings file passed with `--settings`.
pub fn settings_json(
    cfg: &ClaudeConfig,
    verify_commands: &[String],
    deny_write: &[String],
) -> Value {
    let mut allow: Vec<String> = cfg.allowed_tools.clone();
    for c in verify_commands {
        allow.push(format!("Bash({c})"));
        allow.push(format!("Bash({c} *)"));
    }
    let mut deny: Vec<String> = deny_write.iter().map(|p| format!("Edit({p})")).collect();
    deny.extend([
        "Read(**/.git/**)".to_string(),
        "Edit(**/.git/**)".to_string(),
    ]);
    let mut settings = json!({
        "permissions": {
            "allow": allow,
            "deny": deny,
            "defaultMode": cfg.permission_mode,
            "disableBypassPermissionsMode": "disable",
        },
        "pluginConfigs": {
            "cc-plugin-agents-md@builtin": { "options": { "instructionFiles": "managed-only" } }
        },
    });
    if cfg.sandbox != Sandbox::Off {
        settings["sandbox"] = json!({
            "enabled": true,
            "allowUnsandboxedCommands": false,
            "failIfUnavailable": cfg.sandbox == Sandbox::Required,
        });
    }
    settings
}

/// One-line progress summary of a tool call.
fn tool_summary(input: &Value) -> String {
    let s = ["file_path", "command", "pattern", "path", "url"]
        .iter()
        .find_map(|k| input.get(*k).and_then(|v| v.as_str()))
        .unwrap_or("");
    let s = s.lines().next().unwrap_or("");
    if s.chars().count() > 80 {
        format!("{}…", s.chars().take(79).collect::<String>())
    } else {
        s.to_string()
    }
}

/// What we learn from Claude's `stream-json` output.
#[derive(Debug, Default, Clone)]
pub struct StreamResult {
    pub subtype: Option<String>,
    pub is_error: bool,
    pub result: Option<String>,
    pub errors: Vec<String>,
    pub structured: Option<Value>,
    pub turns: Option<u32>,
    pub cost_usd: Option<f64>,
}

/// Feeds one stdout line; returns a progress event if the line is a tool use.
pub fn parse_line(line: &str, acc: &mut StreamResult) -> Vec<AgentEvent> {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return Vec::new();
    };
    match v.get("type").and_then(|t| t.as_str()) {
        Some("assistant") => v
            .pointer("/message/content")
            .and_then(|c| c.as_array())
            .map(|blocks| {
                blocks
                    .iter()
                    .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("tool_use"))
                    .map(|b| AgentEvent::ToolUse {
                        name: b
                            .get("name")
                            .and_then(|n| n.as_str())
                            .unwrap_or("tool")
                            .to_string(),
                        summary: b.get("input").map(tool_summary).unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Some("result") => {
            acc.subtype = v
                .get("subtype")
                .and_then(|s| s.as_str())
                .map(str::to_string);
            acc.is_error = v.get("is_error").and_then(|b| b.as_bool()).unwrap_or(false);
            acc.result = v.get("result").and_then(|s| s.as_str()).map(str::to_string);
            acc.errors = v
                .get("errors")
                .and_then(|e| e.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            acc.structured = v.get("structured_output").cloned().filter(|s| !s.is_null());
            acc.turns = v
                .get("num_turns")
                .and_then(|n| n.as_u64())
                .map(|n| n as u32);
            acc.cost_usd = v.get("total_cost_usd").and_then(|n| n.as_f64());
            Vec::new()
        }
        _ => Vec::new(),
    }
}

/// Decides the outcome from the process result and the stream.
pub fn outcome(exit_ok: bool, describe: &str, acc: &StreamResult) -> (bool, Option<String>) {
    match acc.subtype.as_deref() {
        None => (
            false,
            Some(format!("agent exited without a result ({describe})")),
        ),
        Some("success") if !acc.is_error && exit_ok => (true, None),
        // The work is done; only the structured report failed. Everything counts as partial.
        Some("error_max_structured_output_retries") => (true, None),
        Some(sub) => {
            let detail = if acc.errors.is_empty() {
                sub.to_string()
            } else {
                format!("{sub}: {}", acc.errors.join("; "))
            };
            (false, Some(detail))
        }
    }
}

impl AgentRunner for ClaudeRunner {
    fn name(&self) -> &'static str {
        "claude"
    }

    fn preflight(&self) -> anyhow::Result<()> {
        check_config(&self.cfg)?;
        let Some(bin) = which(&self.cfg.binary) else {
            return Err(fail(
                USAGE,
                format!(
                    "`{}` (Claude Code) was not found. Install it: npm install -g @anthropic-ai/claude-code, or curl -fsSL https://claude.ai/install.sh | bash. Or choose another runner with --runner / agent.runner.",
                    self.cfg.binary
                ),
            ));
        };
        let out = std::process::Command::new(&bin).arg("--version").output();
        let version = out
            .ok()
            .and_then(|o| parse_version(&String::from_utf8_lossy(&o.stdout)));
        match version {
            Some(v) if v >= MIN_VERSION => Ok(()),
            Some((a, b, c)) => Err(fail(
                USAGE,
                format!(
                    "Claude Code {a}.{b}.{c} is too old; Scripture needs ≥ {}.{}.{} (npm install -g @anthropic-ai/claude-code@latest)",
                    MIN_VERSION.0, MIN_VERSION.1, MIN_VERSION.2
                ),
            )),
            None => Err(fail(
                USAGE,
                format!("could not determine the version of {}", bin.display()),
            )),
        }
    }

    fn report_hint(&self, _: &RunDir, _: u32) -> ReportHint {
        ReportHint::StructuredOutput
    }

    fn run(
        &self,
        req: &AgentRequest<'_>,
        events: &mut dyn FnMut(AgentEvent),
    ) -> anyhow::Result<AgentOutcome> {
        let settings = settings_json(&self.cfg, &req.verify_commands, &req.deny_write);
        let settings_file = req.run.write_new(
            &format!("claude-settings-{}.json", req.attempt),
            serde_json::to_string_pretty(&settings)?.as_bytes(),
        )?;
        let rules_file = req
            .run
            .write_new(&format!("rules-{}.md", req.attempt), req.rules.as_bytes())?;
        req.run
            .write_new(&format!("prompt-{}.md", req.attempt), req.prompt.as_bytes())?;
        let mut transcript = req
            .run
            .create_file(&format!("transcript-{}.jsonl", req.attempt))?;

        let mut tools: Vec<String> = self
            .cfg
            .allowed_tools
            .iter()
            .map(|t| t.split('(').next().unwrap_or(t).to_string())
            .collect();
        if !req.verify_commands.is_empty() {
            tools.push("Bash".into());
        }
        tools.sort();
        tools.dedup();
        let mut args: Vec<OsString> = vec![
            "-p".into(),
            "--output-format".into(),
            "stream-json".into(),
            "--verbose".into(),
            "--permission-mode".into(),
            self.cfg.permission_mode.clone().into(),
            "--permission-prompts".into(),
            "none".into(),
            "--settings".into(),
            settings_file.into_os_string(),
            "--strict-mcp-config".into(),
            "--tools".into(),
            tools.join(",").into(),
            "--append-system-prompt-file".into(),
            rules_file.into_os_string(),
            "--json-schema".into(),
            REPORT_SCHEMA.into(),
            "--no-session-persistence".into(),
            "--max-turns".into(),
            self.cfg.max_turns.to_string().into(),
        ];
        if self.cfg.max_budget_usd > 0.0 {
            args.push("--max-budget-usd".into());
            args.push(format!("{:.2}", self.cfg.max_budget_usd).into());
        }
        if !self.cfg.model.is_empty() {
            args.push("--model".into());
            args.push(self.cfg.model.clone().into());
        }
        let bare = match self.cfg.bare {
            Toggle3::Always => true,
            Toggle3::Never => false,
            Toggle3::Auto => req.env.get("ANTHROPIC_API_KEY").is_some(),
        };
        if bare {
            args.push("--bare".into());
        }
        args.extend(self.cfg.extra_args.iter().map(OsString::from));

        let mut env = req.env.clone();
        env.set("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1");
        env.set("DISABLE_AUTOUPDATER", "1");
        if self.cfg.sandbox != Sandbox::Off {
            env.set("CLAUDE_CODE_SUBPROCESS_ENV_SCRUB", "1");
        }
        let program = which(&self.cfg.binary)
            .map(|p| p.into_os_string())
            .unwrap_or_else(|| self.cfg.binary.clone().into());
        let mut acc = StreamResult::default();
        let events = std::cell::RefCell::new(events);
        let result = process::run(
            Spawn {
                program: &program,
                args,
                cwd: &req.workdir,
                env: &env,
                stdin: Some(format!("{}\n", req.prompt).into_bytes()),
                timeout: req.timeout,
            },
            &mut |line| {
                let _ = writeln!(transcript, "{line}");
                for e in parse_line(line, &mut acc) {
                    (events.borrow_mut())(e);
                }
            },
            &mut |line| (events.borrow_mut())(AgentEvent::Text(line.to_string())),
        )?;
        let (success, error) = outcome(result.success(), &result.describe(), &acc);
        let report = acc.structured.as_ref().and_then(report::from_value);
        Ok(AgentOutcome {
            success,
            summary: report
                .as_ref()
                .map(|r| r.summary.clone())
                .filter(|s| !s.is_empty())
                .or(acc.result.clone()),
            report,
            turns: acc.turns,
            cost_usd: acc.cost_usd,
            error,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versions() {
        assert_eq!(parse_version("2.1.295 (Claude Code)\n"), Some((2, 1, 295)));
        assert!(parse_version("garbage").is_none());
        assert!((2, 1, 300) >= MIN_VERSION && (2, 0, 999) < MIN_VERSION);
    }

    #[test]
    fn stream_parsing_and_outcomes() {
        let mut acc = StreamResult::default();
        let ev = parse_line(
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Edit","input":{"file_path":"src/a.rs"}}]}}"#,
            &mut acc,
        );
        assert!(
            matches!(&ev[0], AgentEvent::ToolUse { name, summary } if name == "Edit" && summary == "src/a.rs")
        );
        assert!(parse_line("not json", &mut acc).is_empty());
        assert!(parse_line(r#"{"type":"future_event","x":1}"#, &mut acc).is_empty());
        parse_line(
            r#"{"type":"result","subtype":"success","is_error":false,"result":"ok","num_turns":7,"total_cost_usd":0.42,"structured_output":{"summary":"did it","entities":{}}}"#,
            &mut acc,
        );
        assert_eq!(outcome(true, "exit code 0", &acc), (true, None));
        assert_eq!(acc.turns, Some(7));
        assert_eq!(
            report::from_value(acc.structured.as_ref().unwrap())
                .unwrap()
                .summary,
            "did it"
        );

        let mut max = StreamResult::default();
        parse_line(
            r#"{"type":"result","subtype":"error_max_turns","is_error":true,"errors":["reached 100 turns"]}"#,
            &mut max,
        );
        let (ok, err) = outcome(false, "exit code 1", &max);
        assert!(!ok && err.unwrap().contains("error_max_turns: reached 100 turns"));

        let none = StreamResult::default();
        assert!(!outcome(true, "exit code 0", &none).0);
        let mut retries = StreamResult::default();
        parse_line(
            r#"{"type":"result","subtype":"error_max_structured_output_retries","is_error":true}"#,
            &mut retries,
        );
        assert!(outcome(false, "exit code 1", &retries).0);
    }

    #[test]
    fn settings_deny_spec_and_protected_paths() {
        let cfg = ClaudeConfig::default();
        let s = settings_json(
            &cfg,
            &["cargo test".into()],
            &["//repo/scripture/**".into(), "**/.github/**".into()],
        );
        let allow: Vec<&str> = s["permissions"]["allow"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert!(allow.contains(&"Bash(cargo test)") && allow.contains(&"Bash(cargo test *)"));
        let deny: Vec<&str> = s["permissions"]["deny"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert!(deny.contains(&"Edit(//repo/scripture/**)") && deny.contains(&"Read(**/.git/**)"));
        assert_eq!(s["permissions"]["defaultMode"], "dontAsk");
        assert!(s.get("sandbox").is_none());
    }

    #[test]
    fn extra_args_are_allowlisted() {
        let mut cfg = ClaudeConfig::default();
        cfg.extra_args = vec!["--model".into(), "opus".into(), "--debug".into()];
        assert!(check_config(&cfg).is_ok());
        cfg.extra_args = vec!["--permission-mode=bypassPermissions".into()];
        assert!(check_config(&cfg).is_err());
        cfg.extra_args = vec!["--add-dir".into(), "/".into()];
        assert!(check_config(&cfg).is_err());
        cfg.extra_args = vec![];
        cfg.permission_mode = "bypassPermissions".into();
        assert!(check_config(&cfg).is_err());
    }
}
