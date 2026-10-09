use std::collections::HashSet;

use scripture_core::Config;
use scripture_core::config::CONFIG_FILE;
use scripture_core::diagnostic::{Severity, normalize, summarize};
use scripture_core::validate::{
    ListGlobProbe, ValidateOptions, digest_mismatches, execution_config_changes, validate,
};

use crate::cli::CheckArgs;
use crate::ctx::{Ctx, Loaded};
use crate::exit::{OK, PROBLEMS};
use crate::output::{CheckFormat, diagnostics_github, diagnostics_json, diagnostics_text};

pub fn run(ctx: &Ctx, args: CheckArgs) -> anyhow::Result<u8> {
    let loaded = ctx.load()?;
    let probe = if args.no_code_globs {
        None
    } else {
        Some(ListGlobProbe {
            files: code_files(&loaded),
        })
    };
    let opts = ValidateOptions {
        lock: Some(&loaded.lock),
        lock_error: loaded.lock_error.clone(),
        code_probe: probe.as_ref().map(|p| p as _),
    };
    let mut diags = validate(&loaded.ws, &loaded.graph, &opts);
    if let Some(git) = &loaded.git {
        let prefix = loaded.ws.roots.spec_prefix.trim_end_matches('/');
        if let Ok(index) = git.index_blobs(if prefix.is_empty() { "." } else { prefix }) {
            let dirty: HashSet<String> = git
                .status()
                .unwrap_or_default()
                .into_iter()
                .map(|e| e.path)
                .collect();
            diags.extend(digest_mismatches(&loaded.ws, &index, &dirty));
        }
        if let Some(base) = &args.base {
            let path = format!("{}{CONFIG_FILE}", loaded.ws.roots.spec_prefix);
            match git.show_file(base, &path) {
                Ok(Some(text)) => match Config::parse(&text) {
                    Ok(base_cfg) => {
                        diags.extend(execution_config_changes(&base_cfg, &loaded.ws.config))
                    }
                    Err(e) => crate::output::warn(format!("could not parse {path} at {base}: {e}")),
                },
                Ok(None) => {}
                Err(e) => crate::output::warn(format!("could not read {path} at {base}: {e}")),
            }
        }
    }
    normalize(&mut diags);
    let prefix = &loaded.ws.roots.spec_prefix;
    match args.format {
        CheckFormat::Text => anstream::print!("{}", diagnostics_text(&diags, prefix)),
        CheckFormat::Json => println!("{}", diagnostics_json(&diags)),
        CheckFormat::Github => {
            print!("{}", diagnostics_github(&diags, prefix));
            let s = summarize(&diags);
            eprintln!(
                "scripture check: {} error(s), {} warning(s), {} info",
                s.errors, s.warnings, s.infos
            );
        }
    }
    let failing = diags
        .iter()
        .any(|d| d.severity == Severity::Error || (args.strict && d.severity == Severity::Warning));
    Ok(if failing { PROBLEMS } else { OK })
}

/// Files under the code root (code-root-relative), honouring `.gitignore`.
pub(crate) fn code_files(loaded: &Loaded) -> Vec<String> {
    let ws = &loaded.ws;
    let code_prefix = ws.roots.code_prefix.clone();
    if let Some(git) = &loaded.git {
        let spec = if code_prefix.is_empty() {
            String::new()
        } else {
            code_prefix.trim_end_matches('/').to_string()
        };
        if let Ok(files) = git.ls_files(&spec) {
            return files
                .into_iter()
                .filter_map(|f| f.strip_prefix(code_prefix.as_str()).map(str::to_string))
                .collect();
        }
    }
    let mut out = Vec::new();
    for entry in ignore::WalkBuilder::new(&ws.roots.code_root)
        .hidden(true)
        .build()
        .flatten()
    {
        if entry.file_type().is_some_and(|t| t.is_file())
            && let Ok(rel) = entry.path().strip_prefix(&ws.roots.code_root)
        {
            out.push(
                rel.components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/"),
            );
        }
    }
    out
}
