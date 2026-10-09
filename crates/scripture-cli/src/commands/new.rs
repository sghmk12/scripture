use anyhow::Context as _;
use scripture_core::model::check_id;
use scripture_core::workspace::title_from_id;

use crate::cli::NewArgs;
use crate::ctx::Ctx;
use crate::exit::{OK, USAGE, fail};
use crate::output::{GREEN, paint};
use crate::templates;

pub fn run(ctx: &Ctx, args: NewArgs) -> anyhow::Result<u8> {
    let loaded = ctx.load()?;
    let ws = &loaded.ws;
    let Some(kind) = ws.kinds.get(&args.kind) else {
        let known: Vec<&str> = ws.kinds.names().collect();
        return Err(fail(
            USAGE,
            format!("unknown kind `{}` (kinds: {})", args.kind, known.join(", ")),
        ));
    };
    let id = args
        .id
        .trim()
        .trim_matches('/')
        .trim_end_matches(".md")
        .to_string();
    check_id(&id).map_err(|r| fail(USAGE, format!("invalid id `{id}`: {r}")))?;
    if id == "root" {
        return Err(fail(
            USAGE,
            "the id `root` is reserved for the spec root's README.md",
        ));
    }
    if ws.get(&id).is_some() {
        return Err(fail(USAGE, format!("entity `{id}` already exists")));
    }
    let rel = if args.folder {
        format!("{id}/README.md")
    } else {
        format!("{id}.md")
    };
    let path = ws.roots.spec_root.join(&rel);
    if path.exists() {
        return Err(fail(USAGE, format!("{} already exists", path.display())));
    }
    let template = match kind.template.as_deref() {
        Some(t) => std::fs::read_to_string(ws.roots.spec_root.join(t))
            .with_context(|| format!("could not read template {t}"))?,
        None => {
            let custom = ws
                .roots
                .spec_root
                .join("_templates")
                .join(format!("{}.md", args.kind));
            std::fs::read_to_string(&custom)
                .unwrap_or_else(|_| templates::kind_template(&args.kind).to_string())
        }
    };
    let name = id.rsplit('/').next().unwrap_or(&id).to_string();
    let title = args.title.clone().unwrap_or_else(|| title_from_id(&id));
    let text = templates::render(
        &template,
        &[
            ("id", &id),
            ("name", &name),
            ("title", &title),
            ("kind", &args.kind),
        ],
    );
    let text = set_status(&text, if args.active { "active" } else { "draft" });
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, text).with_context(|| format!("could not write {}", path.display()))?;
    anstream::println!("{} {}", paint(GREEN, "Created"), ws.repo_path(&rel));
    Ok(OK)
}

/// Sets `status:` in the frontmatter (replacing an existing line, or adding one after `kind:`).
fn set_status(text: &str, status: &str) -> String {
    let Some(rest) = text.strip_prefix("---\n") else {
        return format!("---\nstatus: {status}\n---\n\n{text}");
    };
    let Some(end) = rest.find("\n---\n") else {
        return text.to_string();
    };
    let (fm, body) = rest.split_at(end);
    let mut lines: Vec<String> = fm
        .lines()
        .filter(|l| !l.starts_with("status:"))
        .map(str::to_string)
        .collect();
    let at = lines
        .iter()
        .position(|l| l.starts_with("kind:"))
        .map(|i| i + 1)
        .unwrap_or(lines.len());
    lines.insert(at, format!("status: {status}"));
    format!("---\n{}{}", lines.join("\n"), body)
}

#[cfg(test)]
mod tests {
    use super::set_status;

    #[test]
    fn status_is_set_in_frontmatter() {
        assert_eq!(
            set_status("---\nkind: x\nstatus: draft\n---\n# T\n", "active"),
            "---\nkind: x\nstatus: active\n---\n# T\n"
        );
        assert_eq!(
            set_status("---\nkind: x\n---\n# T\n", "draft"),
            "---\nkind: x\nstatus: draft\n---\n# T\n"
        );
        assert_eq!(
            set_status("# T\n", "draft"),
            "---\nstatus: draft\n---\n\n# T\n"
        );
    }
}
