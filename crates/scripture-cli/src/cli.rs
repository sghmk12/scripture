//! Command-line interface definition.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use scripture_core::config::RunnerKind;

use crate::output::{CheckFormat, Format};

#[derive(Debug, Parser)]
#[command(
    name = "scripture",
    version,
    about = "Specification-first engineering: write object-oriented Markdown specs; agents implement the changes.",
    long_about = "Scripture keeps a graph of Markdown specifications beside your code (scripture/). \
                  Changes to the spec are turned into code by an agent and reviewed as pull requests.\n\n\
                  Exit codes: 0 ok · 1 problems found · 2 usage/config/environment · 3 agent failed · \
                  4 verification failed · 5 git/forge failure · 130/143 interrupted.",
    propagate_version = true
)]
pub struct Cli {
    /// Run as if started in DIR.
    #[arg(short = 'C', global = true, value_name = "DIR")]
    pub chdir: Option<PathBuf>,
    /// Spec root (the directory containing scripture.toml); skips discovery.
    #[arg(long, global = true, env = "SCRIPTURE_ROOT", value_name = "DIR")]
    pub root: Option<PathBuf>,
    /// When to use colour.
    #[arg(long, global = true, value_enum, default_value_t = ColorWhen::Auto)]
    pub color: ColorWhen,
    /// More output (repeatable).
    #[arg(short, long, global = true, action = clap::ArgAction::Count)]
    pub verbose: u8,
    /// Less output.
    #[arg(short, long, global = true)]
    pub quiet: bool,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ColorWhen {
    Auto,
    Always,
    Never,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Create a Scripture workspace in this repository.
    Init(InitArgs),
    /// Scaffold a new entity from its kind's template.
    New(NewArgs),
    /// Validate the workspace.
    Check(CheckArgs),
    /// List entities.
    Ls(LsArgs),
    /// Show one entity: relations, backlinks, inheritance, code, sync status.
    Show(ShowArgs),
    /// Print the relationship graph (dot, mermaid or json).
    Graph(GraphArgs),
    /// Show pending changes between the spec and the lock.
    Status(StatusArgs),
    /// Show change sets: their documents, implementation PR and merge status.
    Sets(SetsArgs),
    /// Show semantic and textual diffs of pending changes.
    Diff(DiffArgs),
    /// Record entities as implemented at their current spec content.
    Lock(LockArgs),
    /// Print the agent prompt that `apply` would use, without running an agent.
    Plan(PlanArgs),
    /// Implement pending changes with an agent.
    Apply(ApplyArgs),
    /// CI: converge implementation pull requests on the spec.
    Reconcile(ReconcileArgs),
    /// CI: validate and publish the output of `reconcile --phase implement`.
    Publish(PublishArgs),
    /// Open the desktop app on this workspace.
    Gui(GuiArgs),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum WorkflowMode {
    /// Two jobs: the agent never holds a write token (recommended).
    Secure,
    /// One job with the default GITHUB_TOKEN; quick to try, less isolated.
    Eval,
}

#[derive(Debug, Args)]
pub struct InitArgs {
    /// Where to create the workspace (default: <repo root>/scripture).
    #[arg(long)]
    pub dir: Option<PathBuf>,
    /// Also write GitHub Actions workflows.
    #[arg(long)]
    pub github: bool,
    /// Workflow flavour for --github.
    #[arg(long, value_enum, default_value_t = WorkflowMode::Secure, requires = "github")]
    pub mode: WorkflowMode,
    /// Rewrite Scripture's own files if the workspace exists (never touches entities).
    #[arg(long)]
    pub force: bool,
}

#[derive(Debug, Args)]
pub struct NewArgs {
    /// Entity kind (system, module, class, interface, utility, data, service, api, event, …).
    pub kind: String,
    /// Entity id, e.g. billing/invoice.
    pub id: String,
    /// Title (default: title-cased last id segment).
    #[arg(long)]
    pub title: Option<String>,
    /// Create <id>/README.md (a folder entity) instead of <id>.md.
    #[arg(long)]
    pub folder: bool,
    /// Create as `status: active` (for describing existing code) instead of draft.
    #[arg(long)]
    pub active: bool,
}

#[derive(Debug, Args)]
pub struct CheckArgs {
    #[arg(long, value_enum, default_value_t = CheckFormat::Text)]
    pub format: CheckFormat,
    /// Treat warnings as failures.
    #[arg(long)]
    pub strict: bool,
    /// Skip checking that `code:` globs match files.
    #[arg(long)]
    pub no_code_globs: bool,
    /// Warn when execution-affecting config changed relative to this revision.
    #[arg(long, value_name = "REV")]
    pub base: Option<String>,
}

#[derive(Debug, Args)]
pub struct LsArgs {
    #[arg(long)]
    pub kind: Option<String>,
    #[arg(long)]
    pub status: Option<String>,
    #[arg(long)]
    pub tag: Option<String>,
    #[arg(long, value_enum, default_value_t = Format::Text)]
    pub format: Format,
}

#[derive(Debug, Args)]
pub struct ShowArgs {
    /// Entity id or spec path.
    pub id: String,
    #[arg(long, value_enum, default_value_t = Format::Text)]
    pub format: Format,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum GraphFormat {
    Dot,
    Mermaid,
    Json,
}

#[derive(Debug, Args)]
pub struct GraphArgs {
    #[arg(long, value_enum, default_value_t = GraphFormat::Mermaid)]
    pub format: GraphFormat,
    /// Only the neighbourhood of this entity.
    #[arg(long)]
    pub focus: Option<String>,
    /// Hops around --focus.
    #[arg(long, default_value_t = 2)]
    pub depth: usize,
}

#[derive(Debug, Args)]
pub struct StatusArgs {
    #[arg(long, value_enum, default_value_t = Format::Text)]
    pub format: Format,
    /// Exit 1 if actionable changes are pending.
    #[arg(long)]
    pub check: bool,
    /// With --check: only fail for spec changes made since REV, and only when code
    /// outside the spec also changed (a PR that changes spec and code must lock).
    #[arg(long, value_name = "REV", requires = "check")]
    pub since: Option<String>,
}

#[derive(Debug, Args)]
pub struct DiffArgs {
    /// Limit to these entities.
    pub ids: Vec<String>,
    #[arg(long, value_enum, default_value_t = Format::Text)]
    pub format: Format,
    /// Only headers and semantic summaries.
    #[arg(long)]
    pub stat: bool,
}

#[derive(Debug, Args)]
pub struct LockArgs {
    /// Entities to record as implemented.
    pub ids: Vec<String>,
    /// Record every pending (actionable or cosmetic) change.
    #[arg(long, conflicts_with = "ids")]
    pub all: bool,
}

#[derive(Debug, Args)]
pub struct PlanArgs {
    /// Limit to these entities.
    pub ids: Vec<String>,
    /// Write to a file instead of stdout.
    #[arg(long)]
    pub out: Option<PathBuf>,
    /// Also print the rules (system prompt) first.
    #[arg(long)]
    pub rules: bool,
    /// Allow more changes than `sync.max_changes`.
    #[arg(long)]
    pub allow_large: bool,
}

#[derive(Debug, Args)]
pub struct ApplyArgs {
    /// Limit to these entities (default: all actionable changes).
    pub ids: Vec<String>,
    /// Override `agent.runner`.
    #[arg(long, value_enum)]
    pub runner: Option<RunnerArg>,
    /// Allow uncommitted changes outside the spec root.
    #[arg(long)]
    pub allow_dirty: bool,
    /// Don't fail when a requested id has nothing pending.
    #[arg(long)]
    pub allow_noop: bool,
    /// Allow more changes than `sync.max_changes`.
    #[arg(long)]
    pub allow_large: bool,
    /// Commit the result.
    #[arg(long)]
    pub commit: bool,
    /// Create a branch, commit, push and open a pull request.
    #[arg(long)]
    pub pr: bool,
    /// Branch name for --pr (default: scripture/apply/<slug>).
    #[arg(long)]
    pub branch: Option<String>,
    /// Skip verification commands.
    #[arg(long)]
    pub no_verify: bool,
    /// Don't ask for confirmation.
    #[arg(short, long)]
    pub yes: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum RunnerArg {
    Claude,
    Command,
    Print,
}

impl From<RunnerArg> for RunnerKind {
    fn from(r: RunnerArg) -> Self {
        match r {
            RunnerArg::Claude => RunnerKind::Claude,
            RunnerArg::Command => RunnerKind::Command,
            RunnerArg::Print => RunnerKind::Print,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Phase {
    /// Decide, run agents and publish in one process (local, evaluation mode).
    All,
    /// Decide and run agents; write the plan + bundle for `scripture publish`.
    Implement,
}

#[derive(Debug, Args)]
pub struct ReconcileArgs {
    #[arg(long, value_enum, default_value_t = Phase::All)]
    pub phase: Phase,
    /// Output directory for --phase implement (default: $RUNNER_TEMP/scripture-plan or ./scripture-plan).
    #[arg(long)]
    pub out: Option<PathBuf>,
    /// Base branch (default: github.base, else the forge's default branch).
    #[arg(long)]
    pub base: Option<String>,
    #[arg(long, default_value = "origin")]
    pub remote: String,
    /// Only these groups.
    #[arg(long = "group")]
    pub groups: Vec<String>,
    /// Retry these groups despite rejection or failure memory.
    #[arg(long = "retry", value_delimiter = ' ', num_args = 0..)]
    pub retry: Vec<String>,
    /// Don't start new agent work after this long (e.g. 120m, 2h, 90s).
    #[arg(long)]
    pub deadline: Option<String>,
    /// Allow more changes than `sync.max_changes` in total.
    #[arg(long)]
    pub allow_large: bool,
    /// Print decisions; write nothing.
    #[arg(long)]
    pub dry_run: bool,
    /// Override `agent.runner`.
    #[arg(long, value_enum)]
    pub runner: Option<RunnerArg>,
}

#[derive(Debug, Args)]
pub struct PublishArgs {
    /// Directory written by `reconcile --phase implement`.
    pub dir: Option<PathBuf>,
    #[arg(long, default_value = "origin")]
    pub remote: String,
    /// Groups to retry (must match what `reconcile --retry` was given).
    #[arg(long = "retry", value_delimiter = ' ', num_args = 0..)]
    pub retry: Vec<String>,
    /// Validate and print actions; write nothing.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SetsFormat {
    Text,
    Json,
}

#[derive(Debug, Args)]
pub struct SetsArgs {
    #[arg(long, value_enum, default_value_t = SetsFormat::Text)]
    pub format: SetsFormat,
    #[arg(long, default_value = "origin")]
    pub remote: String,
}

#[derive(Debug, Args)]
pub struct GuiArgs {
    /// Spec root or any directory in the repository.
    pub path: Option<PathBuf>,
}
