//! Terminal output: styles and diagnostics rendering.

use std::io::Write;

use anstyle::{AnsiColor, Effects, Style};
use scripture_core::diagnostic::{Diagnostic, Severity, summarize};
use serde_json::json;

pub const BOLD: Style = Style::new().effects(Effects::BOLD);
pub const DIM: Style = Style::new().effects(Effects::DIMMED);
pub const RED: Style = Style::new()
    .fg_color(Some(anstyle::Color::Ansi(AnsiColor::Red)))
    .effects(Effects::BOLD);
pub const YELLOW: Style = Style::new()
    .fg_color(Some(anstyle::Color::Ansi(AnsiColor::Yellow)))
    .effects(Effects::BOLD);
pub const BLUE: Style = Style::new()
    .fg_color(Some(anstyle::Color::Ansi(AnsiColor::Blue)))
    .effects(Effects::BOLD);
pub const GREEN: Style = Style::new().fg_color(Some(anstyle::Color::Ansi(AnsiColor::Green)));
pub const CYAN: Style = Style::new().fg_color(Some(anstyle::Color::Ansi(AnsiColor::Cyan)));

/// `text` wrapped in `style`.
pub fn paint(style: Style, text: impl std::fmt::Display) -> String {
    format!("{style}{text}{style:#}")
}

/// Prints a progress/info line to stderr unless quiet.
pub fn note(quiet: bool, msg: impl std::fmt::Display) {
    if !quiet {
        let _ = writeln!(anstream::stderr(), "{msg}");
    }
}

pub fn warn(msg: impl std::fmt::Display) {
    let _ = writeln!(anstream::stderr(), "{} {msg}", paint(YELLOW, "warning:"));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Format {
    Text,
    Json,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum CheckFormat {
    Text,
    Json,
    Github,
}

fn severity_style(s: Severity) -> Style {
    match s {
        Severity::Error => RED,
        Severity::Warning => YELLOW,
        Severity::Info => BLUE,
    }
}

/// Human-readable diagnostics. `spec_dir` prefixes paths so they are clickable from
/// the repository root.
pub fn diagnostics_text(diags: &[Diagnostic], spec_prefix: &str) -> String {
    let mut out = String::new();
    for d in diags {
        let loc = match (&d.path, d.line) {
            (Some(p), Some(l)) => format!("{spec_prefix}{p}:{l}"),
            (Some(p), None) => format!("{spec_prefix}{p}"),
            _ => String::new(),
        };
        let head = paint(
            severity_style(d.severity),
            format!("{}[{}]", d.severity.as_str(), d.code),
        );
        out.push_str(&format!("{head} {} {}\n", paint(BOLD, loc), d.message));
        if let Some(h) = &d.hint {
            out.push_str(&format!("  {} {h}\n", paint(DIM, "= hint:")));
        }
    }
    let s = summarize(diags);
    out.push_str(&format!(
        "{} {} error(s), {} warning(s), {} info\n",
        if s.errors > 0 {
            paint(RED, "✗")
        } else {
            paint(GREEN, "✓")
        },
        s.errors,
        s.warnings,
        s.infos
    ));
    out
}

pub fn diagnostics_json(diags: &[Diagnostic]) -> String {
    let v = json!({
        "schema": "scripture.check/v1",
        "diagnostics": diags,
        "summary": summarize(diags),
    });
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

/// Escapes a workflow-command message (`%`, CR, LF).
pub fn gh_escape_data(s: &str) -> String {
    s.replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

/// Escapes a workflow-command property (`%`, CR, LF, `:`, `,`).
pub fn gh_escape_property(s: &str) -> String {
    gh_escape_data(s).replace(':', "%3A").replace(',', "%2C")
}

pub fn diagnostics_github(diags: &[Diagnostic], spec_prefix: &str) -> String {
    let mut out = String::new();
    for d in diags {
        let level = match d.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "notice",
        };
        let mut props = Vec::new();
        if let Some(p) = &d.path {
            props.push(format!(
                "file={}",
                gh_escape_property(&format!("{spec_prefix}{p}"))
            ));
        }
        if let Some(l) = d.line {
            props.push(format!("line={l}"));
        }
        props.push(format!(
            "title={}",
            gh_escape_property(&format!("{} {}", d.code, d.name))
        ));
        let mut msg = d.message.clone();
        if let Some(h) = &d.hint {
            msg.push_str(&format!(" (hint: {h})"));
        }
        out.push_str(&format!(
            "::{level} {}::{}\n",
            props.join(","),
            gh_escape_data(&msg)
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use scripture_core::diagnostic::{Code, Diagnostic};

    #[test]
    fn github_output_is_escaped() {
        let d = Diagnostic::error(Code::BrokenLink, "a%b\nc").at("x,y:z.md", Some(3));
        let out = diagnostics_github(&[d], "scripture/");
        assert_eq!(
            out,
            "::error file=scripture/x%2Cy%3Az.md,line=3,title=S005 broken-link::a%25b%0Ac\n"
        );
    }
}
