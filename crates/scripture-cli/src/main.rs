//! `scripture`: specification-first engineering.
#![cfg_attr(test, allow(clippy::field_reassign_with_default))]

mod agent;
mod cli;
mod commands;
mod ctx;
mod env;
mod exit;
mod forge;
mod guard;
mod output;
mod process;
mod reconcile;
mod rundir;
mod sanitize;
mod templates;
mod transaction;
mod verify;

use std::io::Write;
use std::process::ExitCode;

use clap::Parser;

use crate::cli::{Cli, ColorWhen};

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.color {
        ColorWhen::Always => anstream::ColorChoice::Always.write_global(),
        ColorWhen::Never => anstream::ColorChoice::Never.write_global(),
        ColorWhen::Auto => {}
    }
    process::install_signal_handlers();
    let cwd = match &cli.chdir {
        Some(dir) => dir.clone(),
        None => std::env::current_dir().unwrap_or_else(|_| ".".into()),
    };
    let ctx = ctx::Ctx {
        cwd,
        root: cli.root.clone(),
        verbose: cli.verbose,
        quiet: cli.quiet,
    };
    match commands::run(&ctx, cli.command) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            let code = exit::code_of(&e);
            let mut err = anstream::stderr();
            let _ = writeln!(err, "{} {e:#}", output::paint(output::RED, "error:"));
            ExitCode::from(code)
        }
    }
}
