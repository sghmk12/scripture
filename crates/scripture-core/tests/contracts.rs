//! Keeps the normative documents and the code from drifting apart.

use std::path::Path;

use scripture_core::workspace::Workspace;
use scripture_core::{Config, Graph, Severity};

fn repo() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

#[test]
fn spec_format_config_example_parses() {
    // spec-format §7.1 shows every key; it must be valid configuration.
    let text = std::fs::read_to_string(repo().join("scripture/spec-format.md")).unwrap();
    let start = text.find("```toml\nversion = 1").expect("§7.1 TOML block") + "```toml\n".len();
    let end = start + text[start..].find("```").unwrap();
    let cfg =
        Config::parse(&text[start..end]).unwrap_or_else(|e| panic!("§7.1 example is invalid: {e}"));
    let defaults = Config::default();
    assert_eq!(
        cfg.sync, defaults.sync,
        "documented [sync] defaults match the code"
    );
    assert_eq!(
        cfg.github, defaults.github,
        "documented [github] defaults match the code"
    );
    assert_eq!(
        cfg.agent.claude, defaults.agent.claude,
        "documented [agent.claude] defaults match the code"
    );
}

#[test]
fn dogfood_workspace_has_no_errors() {
    let ws = Workspace::load(&repo().join("scripture")).unwrap();
    let graph = Graph::build(&ws);
    let diags = scripture_core::validate::validate(&ws, &graph, &Default::default());
    let errors: Vec<_> = diags
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
    // Every component that realises a contract declares it.
    for id in [
        "core/parser",
        "core/status",
        "cli/publisher",
        "desktop/entity-view",
    ] {
        let e = ws.get(id).unwrap_or_else(|| panic!("{id} missing"));
        assert!(!e.relations.is_empty(), "{id} should implement a contract");
    }
}

#[test]
fn diagnostic_registry_matches_the_code() {
    let text = std::fs::read_to_string(repo().join("scripture/core/diagnostic.md")).unwrap();
    for code in scripture_core::Code::ALL {
        let row = format!("| {} | {} |", code.as_str(), code.name());
        assert!(
            text.contains(&row),
            "scripture/core/diagnostic.md lacks `{row}`"
        );
    }
}
