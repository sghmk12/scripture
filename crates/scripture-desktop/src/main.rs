//! `scripture-desktop [path] [--measure-startup]`

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use scripture_desktop::{ScriptureApp, StartOptions};

const USAGE: &str = "\
Usage: scripture-desktop [OPTIONS] [PATH]

Opens a Scripture workspace in a native viewer. PATH may be a spec root, any
directory inside a repository, or omitted for the start screen.

Options:
      --measure-startup  Print the time to first frame and the repaint count over 2 s, then exit
      --no-watch         Do not watch the workspace for changes
  -h, --help             Print help
  -V, --version          Print version";

fn main() -> ExitCode {
    let started = Instant::now();
    let mut opts = StartOptions {
        started,
        ..Default::default()
    };
    for arg in std::env::args_os().skip(1) {
        match arg.to_str() {
            Some("--measure-startup") => opts.measure_startup = true,
            Some("--no-watch") => opts.watch = false,
            Some("-h" | "--help") => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            Some("-V" | "--version") => {
                println!("scripture-desktop {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            Some(s) if s.starts_with('-') => {
                eprintln!("error: unknown option `{s}`\n\n{USAGE}");
                return ExitCode::from(2);
            }
            _ => {
                if opts.path.is_some() {
                    eprintln!("error: more than one path given\n\n{USAGE}");
                    return ExitCode::from(2);
                }
                opts.path = Some(PathBuf::from(arg));
            }
        }
    }
    if let Some(p) = &opts.path
        && !p.exists()
    {
        eprintln!("error: {} does not exist", p.display());
        return ExitCode::from(2);
    }
    let native = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Scripture")
            .with_app_id("scripture-desktop")
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([640.0, 400.0]),
        ..Default::default()
    };
    let result = eframe::run_native(
        "scripture-desktop",
        native,
        Box::new(move |cc| Ok(Box::new(ScriptureApp::new(cc, opts)))),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
