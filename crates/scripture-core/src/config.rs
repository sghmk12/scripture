//! `scripture.toml`: workspace configuration and the kind registry.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const CONFIG_FILE: &str = "scripture.toml";
pub const FORMAT_VERSION: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("could not read {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid scripture.toml: {0}")]
    Parse(String),
    #[error(
        "this workspace uses format version {found}, but this Scripture supports version {FORMAT_VERSION}; it requires a newer Scripture"
    )]
    UnsupportedVersion { found: u32 },
    #[error("this workspace requires Scripture {required}, but this is {running}")]
    VersionMismatch { required: String, running: String },
    #[error("invalid `requires` range {0:?}: {1}")]
    InvalidRequires(String, String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    pub version: u32,
    pub code_root: String,
    pub ignore: Vec<String>,
    pub requires: Option<String>,
    pub defaults: Defaults,
    pub kinds: BTreeMap<String, KindConfig>,
    pub validation: ValidationConfig,
    pub sync: SyncConfig,
    pub agent: AgentConfig,
    pub guard: GuardConfig,
    pub verify: VerifyConfig,
    pub github: GithubConfig,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            version: FORMAT_VERSION,
            code_root: "..".into(),
            ignore: Vec::new(),
            requires: None,
            defaults: Defaults::default(),
            kinds: BTreeMap::new(),
            validation: ValidationConfig::default(),
            sync: SyncConfig::default(),
            agent: AgentConfig::default(),
            guard: GuardConfig::default(),
            verify: VerifyConfig::default(),
            github: GithubConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Defaults {
    pub kind: String,
}

impl Default for Defaults {
    fn default() -> Self {
        Defaults {
            kind: "module".into(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct KindConfig {
    pub description: Option<String>,
    pub required_sections: Option<Vec<String>>,
    pub implementable: Option<bool>,
    pub template: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ValidationConfig {
    pub strict_kinds: bool,
    pub strict_links: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Removals {
    #[default]
    Implement,
    Report,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Cosmetic {
    #[default]
    AutoLock,
    Implement,
}

/// How pending changes are split into change sets, each implemented and merged as one
/// pull request (sync model §8.1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GroupBy {
    /// Changes made by the same spec update, or that overlap an open set, go together.
    #[default]
    Update,
    /// One set per top-level system.
    System,
    /// One set for everything.
    Single,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SyncConfig {
    pub removals: Removals,
    pub cosmetic: Cosmetic,
    pub group_by: GroupBy,
    /// Large-change guard: maximum actionable changes per run or group.
    pub max_changes: usize,
}

impl Default for SyncConfig {
    fn default() -> Self {
        SyncConfig {
            removals: Removals::default(),
            cosmetic: Cosmetic::default(),
            group_by: GroupBy::default(),
            max_changes: 25,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunnerKind {
    #[default]
    Claude,
    Command,
    Print,
}

impl std::fmt::Display for RunnerKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            RunnerKind::Claude => "claude",
            RunnerKind::Command => "command",
            RunnerKind::Print => "print",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AgentConfig {
    pub runner: RunnerKind,
    pub instructions: String,
    pub instructions_file: String,
    pub timeout_secs: u64,
    pub fix_attempts: u32,
    /// Extra environment variable names (or `PREFIX*`) passed to agent and verification.
    pub pass_env: Vec<String>,
    /// Extra environment variable names passed to the agent process only.
    pub credential_env: Vec<String>,
    pub max_prompt_bytes: usize,
    pub max_run_budget_usd: f64,
    pub claude: ClaudeConfig,
    pub command: CommandConfig,
}

impl Default for AgentConfig {
    fn default() -> Self {
        AgentConfig {
            runner: RunnerKind::Claude,
            instructions: String::new(),
            instructions_file: String::new(),
            timeout_secs: 1800,
            fix_attempts: 1,
            pass_env: Vec::new(),
            credential_env: Vec::new(),
            max_prompt_bytes: 400_000,
            max_run_budget_usd: 25.0,
            claude: ClaudeConfig::default(),
            command: CommandConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Toggle3 {
    #[default]
    Auto,
    Always,
    Never,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sandbox {
    #[default]
    Off,
    On,
    Required,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ClaudeConfig {
    pub binary: String,
    pub model: String,
    pub permission_mode: String,
    pub allowed_tools: Vec<String>,
    pub extra_args: Vec<String>,
    pub max_turns: u32,
    pub max_budget_usd: f64,
    pub bare: Toggle3,
    pub sandbox: Sandbox,
}

impl Default for ClaudeConfig {
    fn default() -> Self {
        ClaudeConfig {
            binary: "claude".into(),
            model: String::new(),
            permission_mode: "dontAsk".into(),
            allowed_tools: ["Read", "Glob", "Grep", "Edit", "Write"]
                .map(String::from)
                .to_vec(),
            extra_args: Vec::new(),
            max_turns: 100,
            max_budget_usd: 10.0,
            bare: Toggle3::Auto,
            sandbox: Sandbox::Off,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct CommandConfig {
    pub argv: Vec<String>,
    pub stdin: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct GuardConfig {
    /// Globs (repo-relative) added to the built-in protected paths.
    pub protected_paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct VerifyConfig {
    pub commands: Vec<String>,
    pub timeout_secs: u64,
}

impl Default for VerifyConfig {
    fn default() -> Self {
        VerifyConfig {
            commands: Vec::new(),
            timeout_secs: 900,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct GithubConfig {
    pub base: String,
    pub branch_prefix: String,
    pub labels: Vec<String>,
    pub reviewers: Vec<String>,
    pub bot_name: String,
    pub bot_email: String,
    /// The GitHub App's bot login (`<slug>[bot]`). When set, both reconcile phases
    /// resolve it to `<id>+<login>@users.noreply.github.com` and use that identity
    /// instead of `bot_name`/`bot_email`; failing to resolve it is an error.
    pub bot_login: String,
    pub max_groups_per_run: u32,
    pub max_regenerations: u32,
    pub max_diff_bytes: u64,
    /// A group with pending changes that hasn't reached a tracked state (sync model I9)
    /// for this long fails `publish`. 0 disables the check.
    pub stale_after_hours: u32,
}

impl Default for GithubConfig {
    fn default() -> Self {
        GithubConfig {
            base: String::new(),
            branch_prefix: "scripture/".into(),
            labels: vec!["scripture".into()],
            reviewers: Vec::new(),
            bot_name: "github-actions[bot]".into(),
            bot_email: "41898282+github-actions[bot]@users.noreply.github.com".into(),
            bot_login: String::new(),
            max_groups_per_run: 5,
            max_regenerations: 2,
            max_diff_bytes: 20_000_000,
            stale_after_hours: 24,
        }
    }
}

const DEFAULT_TOML: &str = r#"# Scripture workspace configuration. Reference: docs/plan/04-spec-format.md §7.1
version = 1
code_root = ".."            # the codebase root, relative to this file

[defaults]
kind = "module"

[agent]
runner = "claude"           # "claude" | "command" | "print"
# instructions_file = "_agent.md"

[verify]
commands = []               # e.g. ["cargo test", "npm test"]: run after the agent; the agent may run them too
"#;

impl Config {
    pub fn parse(text: &str) -> Result<Config, ConfigError> {
        // Check the version first so a newer format gets a helpful error even if it
        // also contains keys this version doesn't know.
        if let Ok(table) = text.parse::<toml::Table>()
            && let Some(v) = table.get("version").and_then(|v| v.as_integer())
            && v != i64::from(FORMAT_VERSION)
        {
            return Err(ConfigError::UnsupportedVersion {
                found: v.max(0) as u32,
            });
        }
        let cfg: Config = toml::from_str(text).map_err(|e| ConfigError::Parse(e.to_string()))?;
        if cfg.version != FORMAT_VERSION {
            return Err(ConfigError::UnsupportedVersion { found: cfg.version });
        }
        Ok(cfg)
    }

    pub fn load(path: &Path) -> Result<Config, ConfigError> {
        let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Config::parse(&text)
    }

    /// The configuration `scripture init` writes (without `requires`).
    pub fn default_toml() -> &'static str {
        DEFAULT_TOML
    }

    /// Checks `requires` (a semver range such as `">=0.1, <0.2"`) against the running
    /// Scripture version.
    pub fn check_requires(&self, running: &str) -> Result<(), ConfigError> {
        let Some(req) = self.requires.as_deref().filter(|r| !r.trim().is_empty()) else {
            return Ok(());
        };
        let range = semver::VersionReq::parse(req)
            .map_err(|e| ConfigError::InvalidRequires(req.to_string(), e.to_string()))?;
        let version = semver::Version::parse(running)
            .map_err(|e| ConfigError::InvalidRequires(running.to_string(), e.to_string()))?;
        if range.matches(&version) {
            Ok(())
        } else {
            Err(ConfigError::VersionMismatch {
                required: req.to_string(),
                running: running.to_string(),
            })
        }
    }

    pub fn kind_registry(&self) -> KindRegistry {
        let mut kinds: BTreeMap<String, KindDef> = builtin_kinds()
            .into_iter()
            .map(|k| (k.name.clone(), k))
            .collect();
        for (name, kc) in &self.kinds {
            let entry = kinds.entry(name.clone()).or_insert_with(|| KindDef {
                name: name.clone(),
                description: String::new(),
                required_sections: Vec::new(),
                implementable: false,
                template: None,
                builtin: false,
            });
            if let Some(d) = &kc.description {
                entry.description = d.clone();
            }
            if let Some(r) = &kc.required_sections {
                entry.required_sections = r.clone();
            }
            if let Some(i) = kc.implementable {
                entry.implementable = i;
            }
            if let Some(t) = &kc.template {
                entry.template = Some(t.clone());
            }
        }
        KindRegistry { kinds }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct KindDef {
    pub name: String,
    pub description: String,
    pub required_sections: Vec<String>,
    pub implementable: bool,
    pub template: Option<String>,
    pub builtin: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct KindRegistry {
    kinds: BTreeMap<String, KindDef>,
}

impl KindRegistry {
    pub fn get(&self, kind: &str) -> Option<&KindDef> {
        self.kinds.get(kind)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.kinds.keys().map(String::as_str)
    }

    pub fn iter(&self) -> impl Iterator<Item = &KindDef> {
        self.kinds.values()
    }
}

fn builtin_kinds() -> Vec<KindDef> {
    let k = |name: &str, description: &str, required: &[&str], implementable: bool| KindDef {
        name: name.into(),
        description: description.into(),
        required_sections: required.iter().map(|s| s.to_string()).collect(),
        implementable,
        template: None,
        builtin: true,
    };
    vec![
        k(
            "system",
            "A bounded context or application",
            &["Purpose"],
            false,
        ),
        k("module", "A package, namespace or crate", &[], false),
        k(
            "class",
            "A class or struct with behaviour",
            &["Responsibilities"],
            false,
        ),
        k(
            "interface",
            "An interface, trait or protocol",
            &["Contract"],
            true,
        ),
        k("utility", "Free functions or helpers", &[], false),
        k(
            "data",
            "A value object, schema, DTO or table",
            &["Fields"],
            false,
        ),
        k(
            "service",
            "A process, worker or external integration",
            &["Responsibilities"],
            false,
        ),
        k("api", "An endpoint or RPC surface", &[], false),
        k("event", "A message or domain event", &[], false),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_toml_parses_to_default() {
        let cfg = Config::parse(Config::default_toml()).unwrap();
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn unknown_keys_fail_with_the_key_name() {
        let err = Config::parse("version = 1\n[agent]\nruner = \"x\"\n").unwrap_err();
        assert!(err.to_string().contains("runer"), "{err}");
    }

    #[test]
    fn newer_version_is_rejected() {
        let err = Config::parse("version = 2\nfuture_key = true\n").unwrap_err();
        assert!(
            err.to_string().contains("requires a newer Scripture"),
            "{err}"
        );
    }

    #[test]
    fn missing_version_defaults_to_current() {
        assert_eq!(Config::parse("").unwrap().version, FORMAT_VERSION);
    }

    #[test]
    fn kind_overrides_merge_with_builtins() {
        let cfg = Config::parse(
            "version = 1\n[kinds.class]\nrequired_sections = [\"Methods\"]\n[kinds.command]\ndescription = \"CLI\"\n",
        )
        .unwrap();
        let reg = cfg.kind_registry();
        assert_eq!(reg.get("class").unwrap().required_sections, vec!["Methods"]);
        assert!(reg.get("class").unwrap().builtin);
        assert_eq!(reg.get("command").unwrap().description, "CLI");
        assert!(reg.get("interface").unwrap().implementable);
        assert_eq!(reg.names().count(), 10);
    }

    #[test]
    fn requires_is_checked() {
        let cfg = Config::parse("version = 1\nrequires = \">=0.1, <0.2\"\n").unwrap();
        assert!(cfg.check_requires("0.1.3").is_ok());
        assert!(matches!(
            cfg.check_requires("0.2.0"),
            Err(ConfigError::VersionMismatch { .. })
        ));
        let bad = Config::parse("version = 1\nrequires = \"nope\"\n").unwrap();
        assert!(matches!(
            bad.check_requires("0.1.0"),
            Err(ConfigError::InvalidRequires(..))
        ));
        assert!(Config::default().check_requires("0.1.0").is_ok());
    }

    #[test]
    fn enums_parse_from_lowercase() {
        let cfg = Config::parse(
            "version = 1\n[sync]\nremovals = \"report\"\ncosmetic = \"implement\"\ngroup_by = \"single\"\n[agent]\nrunner = \"command\"\n",
        )
        .unwrap();
        assert_eq!(cfg.sync.removals, Removals::Report);
        assert_eq!(cfg.sync.cosmetic, Cosmetic::Implement);
        assert_eq!(cfg.sync.group_by, GroupBy::Single);
        assert_eq!(cfg.agent.runner, RunnerKind::Command);
    }
}
