use std::path::{Path, PathBuf};

use anyhow::Context as _;
use scripture_core::config::{CONFIG_FILE, Config};
use scripture_core::lock::{LOCK_FILE, Lockfile};
use scripture_core::workspace::{Workspace, find_repo_root};

use crate::cli::{InitArgs, WorkflowMode};
use crate::ctx::Ctx;
use crate::exit::{OK, USAGE, fail};
use crate::output::{BOLD, DIM, GREEN, paint};
use crate::templates;

pub fn run(ctx: &Ctx, args: InitArgs) -> anyhow::Result<u8> {
    let repo_root = find_repo_root(&ctx.cwd).unwrap_or_else(|| ctx.cwd.clone());
    let dir = match &args.dir {
        Some(d) if d.is_absolute() => d.clone(),
        Some(d) => ctx.cwd.join(d),
        None => repo_root.join("scripture"),
    };
    let config_path = dir.join(CONFIG_FILE);
    if config_path.exists() && !args.force {
        return Err(fail(
            USAGE,
            format!(
                "{} already exists (use --force to rewrite Scripture's files)",
                config_path.display()
            ),
        ));
    }
    std::fs::create_dir_all(&dir).with_context(|| format!("could not create {}", dir.display()))?;
    let dir = scripture_core::workspace::canonical(&dir);
    let repo_root = scripture_core::workspace::canonical(&repo_root);

    let minor = {
        let v: Vec<&str> = scripture_core::VERSION.split('.').collect();
        format!(
            ">={}.{}, <{}.{}",
            v[0],
            v[1],
            v[0],
            v[1].parse::<u32>().unwrap_or(0) + 1
        )
    };
    let config = Config::default_toml().replacen(
        "version = 1\n",
        &format!(
            "version = 1\nrequires = \"{minor}\"   # Scripture versions this workspace supports\n"
        ),
        1,
    );
    let mut written: Vec<PathBuf> = Vec::new();
    let mut write = |path: PathBuf, text: &str, overwrite: bool| -> anyhow::Result<()> {
        if path.exists() && !overwrite {
            return Ok(());
        }
        std::fs::write(&path, text)
            .with_context(|| format!("could not write {}", path.display()))?;
        written.push(path);
        Ok(())
    };
    write(config_path, &config, true)?;
    write(dir.join(".gitattributes"), templates::GITATTRIBUTES, true)?;
    let title = repo_root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "System".into());
    let root_entity = dir.join("README.md");
    let wrote_root = !root_entity.exists();
    write(
        root_entity,
        &templates::render(templates::ROOT_ENTITY, &[("title", &title)]),
        false,
    )?;

    // Lock the root entity we wrote so a fresh workspace has nothing pending.
    let lock_path = dir.join(LOCK_FILE);
    let mut lock = if lock_path.exists() && args.force {
        Lockfile::load(&lock_path).unwrap_or_default()
    } else {
        Lockfile::default()
    };
    if wrote_root || !lock_path.exists() {
        let ws = Workspace::load(&dir).context("could not load the new workspace")?;
        if let Some(root) = ws.get("root") {
            lock.set("root", scripture_core::status::lock_entry_for(root, None));
        }
    }
    lock.write(&lock_path)
        .with_context(|| format!("could not write {}", lock_path.display()))?;
    written.push(lock_path);

    if args.github {
        let wf = repo_root.join(".github/workflows");
        std::fs::create_dir_all(&wf)?;
        let spec_dir = relative(&repo_root, &dir);
        let spec_dir = spec_dir
            .trim_start_matches("./")
            .trim_end_matches('/')
            .to_string();
        let base = default_branch(&repo_root);
        let vars = [
            ("action_ref", templates::action_ref()),
            ("base", base),
            ("spec_dir", spec_dir),
        ];
        let vars: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let mut wf_write = |name: &str, tpl: &str| -> anyhow::Result<()> {
            let path = wf.join(name);
            if path.exists() {
                crate::output::warn(format!("{} exists; not overwritten", path.display()));
                return Ok(());
            }
            std::fs::write(&path, templates::render(tpl, &vars))?;
            written.push(path);
            Ok(())
        };
        wf_write("scripture-check.yml", templates::WORKFLOW_CHECK)?;
        match args.mode {
            WorkflowMode::Secure => wf_write("scripture.yml", templates::WORKFLOW_SECURE)?,
            WorkflowMode::Eval => wf_write("scripture.yml", templates::WORKFLOW_EVAL)?,
        }
    }

    anstream::println!(
        "{} Scripture workspace at {}",
        paint(GREEN, "Created"),
        paint(BOLD, dir.display())
    );
    for p in &written {
        println!("  {}", p.strip_prefix(&repo_root).unwrap_or(p).display());
    }
    println!();
    anstream::println!("{}", paint(BOLD, "Next steps"));
    anstream::println!(
        "  scripture new class billing/invoice     {}",
        paint(DIM, "# scaffold an entity (draft)")
    );
    anstream::println!(
        "  scripture check && scripture status     {}",
        paint(DIM, "# validate; see pending changes")
    );
    anstream::println!(
        "  scripture apply                         {}",
        paint(DIM, "# let an agent implement them")
    );
    anstream::println!(
        "  {}",
        paint(
            DIM,
            "Describing existing code? Use `new --active`, then `scripture lock --all`."
        )
    );
    if args.github {
        let spec_dir = relative(&repo_root, &dir);
        println!();
        anstream::println!(
            "{}",
            paint(
                BOLD,
                "Recommended CODEOWNERS (configuration here executes in CI):"
            )
        );
        println!(
            "  /{}/scripture.toml  @your-ci-owners",
            spec_dir.trim_start_matches("./").trim_end_matches('/')
        );
        println!("  /.github/workflows/  @your-ci-owners");
        anstream::println!(
            "  {}",
            paint(
                DIM,
                "See docs/guide/ci-setup.md for the GitHub App and environments."
            )
        );
    }
    Ok(OK)
}

/// `to` relative to `from`, `/`-separated (".." style), "." if equal.
fn relative(from: &Path, to: &Path) -> String {
    let from: Vec<_> = from.components().collect();
    let to: Vec<_> = to.components().collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> = Vec::new();
    for _ in common..from.len() {
        parts.push("..".into());
    }
    for c in &to[common..] {
        parts.push(c.as_os_str().to_string_lossy().into_owned());
    }
    if parts.is_empty() {
        ".".into()
    } else {
        parts.join("/")
    }
}

fn default_branch(repo: &Path) -> String {
    let git = scripture_core::git::Git::discover(repo).ok().flatten();
    git.and_then(|g| g.current_branch().ok().flatten())
        .unwrap_or_else(|| "main".into())
}

#[cfg(test)]
mod tests {
    use super::relative;
    use std::path::Path;

    #[test]
    fn relative_paths() {
        assert_eq!(relative(Path::new("/r/scripture"), Path::new("/r")), "..");
        assert_eq!(
            relative(Path::new("/r"), Path::new("/r/scripture")),
            "scripture"
        );
        assert_eq!(relative(Path::new("/r/a/b"), Path::new("/r/c")), "../../c");
        assert_eq!(relative(Path::new("/r"), Path::new("/r")), ".");
    }
}
