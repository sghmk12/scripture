//! Stable exit codes (see `scripture/cli/README.md`).

use std::fmt;

pub const OK: u8 = 0;
/// The command ran and found problems (`check` errors, `--check` with pending changes).
pub const PROBLEMS: u8 = 1;
/// Usage, configuration or environment error (including preflight, missing tools).
pub const USAGE: u8 = 2;
pub const AGENT: u8 = 3;
pub const VERIFY: u8 = 4;
/// Git or forge failure.
pub const FORGE: u8 = 5;

/// An error that carries its exit code.
#[derive(Debug)]
pub struct Exit {
    pub code: u8,
    pub message: String,
}

impl fmt::Display for Exit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Exit {}

pub fn fail(code: u8, message: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(Exit {
        code,
        message: message.into(),
    })
}

/// The exit code for an error: the innermost [`Exit`] in the chain, else USAGE.
pub fn code_of(err: &anyhow::Error) -> u8 {
    err.chain()
        .find_map(|e| e.downcast_ref::<Exit>())
        .map(|e| e.code)
        .unwrap_or(USAGE)
}

/// Extension to attach an exit code to any error.
pub trait WithCode<T> {
    fn code(self, code: u8) -> anyhow::Result<T>;
}

impl<T, E: Into<anyhow::Error>> WithCode<T> for Result<T, E> {
    fn code(self, code: u8) -> anyhow::Result<T> {
        self.map_err(|e| {
            let e: anyhow::Error = e.into();
            if e.chain().any(|c| c.downcast_ref::<Exit>().is_some()) {
                return e;
            }
            fail(code, format!("{e:#}"))
        })
    }
}
