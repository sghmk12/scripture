//! One module per command.

mod apply;
mod check;
mod diff;
mod gui;
mod init;
mod inspect;
mod lock;
mod new;
mod plan;
mod publish;
mod reconcile;
mod sets;
mod status;

use crate::cli::Command;
use crate::ctx::Ctx;

pub fn run(ctx: &Ctx, command: Command) -> anyhow::Result<u8> {
    match command {
        Command::Init(a) => init::run(ctx, a),
        Command::New(a) => new::run(ctx, a),
        Command::Check(a) => check::run(ctx, a),
        Command::Ls(a) => inspect::ls(ctx, a),
        Command::Show(a) => inspect::show(ctx, a),
        Command::Graph(a) => inspect::graph(ctx, a),
        Command::Status(a) => status::run(ctx, a),
        Command::Sets(a) => sets::run(ctx, a),
        Command::Diff(a) => diff::run(ctx, a),
        Command::Lock(a) => lock::run(ctx, a),
        Command::Plan(a) => plan::run(ctx, a),
        Command::Apply(a) => apply::run(ctx, a),
        Command::Reconcile(a) => reconcile::run(ctx, a),
        Command::Publish(a) => publish::run(ctx, a),
        Command::Gui(a) => gui::run(ctx, a),
    }
}

/// Resolves user-supplied ids/paths to entity ids or lock ids; unknown inputs are errors
/// with suggestions.
pub(crate) fn resolve_ids(
    loaded: &crate::ctx::Loaded,
    inputs: &[String],
) -> anyhow::Result<Vec<String>> {
    let mut out = Vec::new();
    for input in inputs {
        if let Some(e) = loaded.ws.lookup(input) {
            out.push(e.id.to_string());
        } else if loaded.lock.get(input.trim_end_matches(".md")).is_some() {
            out.push(input.trim_end_matches(".md").to_string());
        } else {
            let hints = loaded.ws.suggest(input, 3);
            let hint = if hints.is_empty() {
                String::new()
            } else {
                format!(
                    " (did you mean {}?)",
                    hints
                        .iter()
                        .map(|h| format!("`{h}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            return Err(crate::exit::fail(
                crate::exit::USAGE,
                format!("unknown entity `{input}`{hint}"),
            ));
        }
    }
    Ok(out)
}
