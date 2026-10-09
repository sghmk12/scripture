//! The null agent: prints the plan and changes nothing.

use std::io::Write;

use super::{AgentEvent, AgentOutcome, AgentRequest, AgentRunner};

pub struct PrintRunner;

impl AgentRunner for PrintRunner {
    fn name(&self) -> &'static str {
        "print"
    }

    fn preflight(&self) -> anyhow::Result<()> {
        Ok(())
    }

    fn report_hint(&self, _: &crate::rundir::RunDir, _: u32) -> scripture_core::plan::ReportHint {
        scripture_core::plan::ReportHint::None
    }

    fn run(
        &self,
        req: &AgentRequest<'_>,
        _events: &mut dyn FnMut(AgentEvent),
    ) -> anyhow::Result<AgentOutcome> {
        let mut out = std::io::stdout().lock();
        writeln!(out, "{}", req.rules)?;
        writeln!(out, "{}", req.prompt)?;
        Ok(AgentOutcome {
            success: true,
            summary: Some("printed plan; no changes made".into()),
            ..Default::default()
        })
    }
}
