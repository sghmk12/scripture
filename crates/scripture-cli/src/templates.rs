//! Files written by `init` and `new`.

pub const ROOT_ENTITY: &str = include_str!("templates/root.md");
pub const GITATTRIBUTES: &str = include_str!("templates/gitattributes");
pub const WORKFLOW_CHECK: &str = include_str!("templates/workflows/scripture-check.yml");
pub const WORKFLOW_SECURE: &str = include_str!("templates/workflows/scripture.yml");
pub const WORKFLOW_EVAL: &str = include_str!("templates/workflows/scripture-eval.yml");

/// The built-in template for a kind (spec format §8).
pub fn kind_template(kind: &str) -> &'static str {
    match kind {
        "system" => include_str!("templates/kinds/system.md"),
        "module" => include_str!("templates/kinds/module.md"),
        "class" => include_str!("templates/kinds/class.md"),
        "interface" => include_str!("templates/kinds/interface.md"),
        "utility" => include_str!("templates/kinds/utility.md"),
        "data" => include_str!("templates/kinds/data.md"),
        "service" => include_str!("templates/kinds/service.md"),
        "api" => include_str!("templates/kinds/api.md"),
        "event" => include_str!("templates/kinds/event.md"),
        _ => include_str!("templates/kinds/generic.md"),
    }
}

/// Substitutes `{{key}}` placeholders.
pub fn render(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = template.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("{{{{{k}}}}}"), v);
    }
    out
}

/// The action reference written into workflows: the release tag for released binaries
/// (set by release.yml at build time), else `main`, since a source build has no tag.
pub fn action_ref() -> String {
    option_env!("SCRIPTURE_RELEASE_TAG")
        .unwrap_or("main")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_placeholders() {
        assert_eq!(
            render("a {{x}} {{y}} {{x}}", &[("x", "1"), ("y", "2")]),
            "a 1 2 1"
        );
    }

    #[test]
    fn every_builtin_kind_template_has_its_required_sections() {
        let cfg = scripture_core::Config::default();
        for kind in cfg.kind_registry().iter() {
            let t = kind_template(&kind.name);
            for s in &kind.required_sections {
                assert!(
                    t.contains(&format!("## {s}")),
                    "{} template lacks ## {s}",
                    kind.name
                );
            }
        }
    }

    #[test]
    fn workflows_render_every_placeholder() {
        for w in [WORKFLOW_CHECK, WORKFLOW_SECURE, WORKFLOW_EVAL] {
            let w = render(
                w,
                &[
                    ("action_ref", "v0.1.0"),
                    ("base", "main"),
                    ("spec_dir", "scripture"),
                ],
            );
            for p in ["{{action_ref}}", "{{base}}", "{{spec_dir}}"] {
                assert!(!w.contains(p), "unrendered {p}");
            }
            assert!(w.contains("sghmk12/scripture@v0.1.0"));
            // Every third-party action is pinned to a full commit SHA.
            for line in w
                .lines()
                .filter(|l| l.contains("uses: actions/") && !l.trim_start().starts_with('#'))
            {
                let sha = line
                    .split('@')
                    .nth(1)
                    .unwrap()
                    .split_whitespace()
                    .next()
                    .unwrap();
                assert_eq!(sha.len(), 40, "{line}");
            }
        }
    }
}
