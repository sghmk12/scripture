//! Allowlisted environments for agents and verification (sync model §7.4).

use std::ffi::OsString;

use scripture_core::config::AgentConfig;

#[derive(Debug, Clone, Default)]
pub struct Env {
    pub vars: Vec<(OsString, OsString)>,
}

impl Env {
    pub fn set(&mut self, key: &str, value: impl Into<OsString>) {
        self.vars.retain(|(k, _)| k != key);
        self.vars.push((key.into(), value.into()));
    }

    pub fn get(&self, key: &str) -> Option<&OsString> {
        self.vars.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// Variable names (never values), sorted, for summaries.
    pub fn names(&self) -> Vec<String> {
        let mut n: Vec<String> = self
            .vars
            .iter()
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect();
        n.sort();
        n
    }
}

const BASE: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LANGUAGE",
    "TZ",
    "TMPDIR",
    "TEMP",
    "TMP",
    "TERM",
    "CI",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "RUSTUP_TOOLCHAIN",
    "GOPATH",
    "GOROOT",
    "GOCACHE",
    "GOMODCACHE",
    "GOFLAGS",
    "JAVA_HOME",
    "NVM_DIR",
    "PYENV_ROOT",
    "VIRTUAL_ENV",
    "DOTNET_ROOT",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    // Windows system variables.
    "SYSTEMROOT",
    "COMSPEC",
    "PATHEXT",
    "WINDIR",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "HOMEDRIVE",
    "HOMEPATH",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
];
const BASE_PREFIXES: &[&str] = &["LC_"];

const CREDENTIAL_PREFIXES: &[&str] = &["ANTHROPIC_", "CLAUDE_CODE_"];
const CREDENTIALS: &[&str] = &["CLAUDE_CONFIG_DIR"];

fn matches(name: &str, exact: &[&str], prefixes: &[&str], extra: &[String]) -> bool {
    let upper = name.to_ascii_uppercase();
    let key = if cfg!(windows) { upper.as_str() } else { name };
    exact.contains(&key)
        || prefixes.iter().any(|p| key.starts_with(p))
        || extra.iter().any(|x| match x.strip_suffix('*') {
            Some(prefix) => key.starts_with(prefix),
            None => key == x,
        })
}

fn collect(filter: impl Fn(&str) -> bool) -> Env {
    let mut vars: Vec<(OsString, OsString)> = std::env::vars_os()
        .filter(|(k, _)| k.to_str().is_some_and(&filter))
        .collect();
    vars.sort();
    Env { vars }
}

/// The environment for verification commands: base allowlist + `agent.pass_env`. No
/// credentials of any kind.
pub fn verification_env(cfg: &AgentConfig) -> Env {
    collect(|k| matches(k, BASE, BASE_PREFIXES, &cfg.pass_env))
}

/// The agent's environment: the verification environment plus model credentials.
pub fn agent_env(cfg: &AgentConfig) -> Env {
    collect(|k| {
        matches(k, BASE, BASE_PREFIXES, &cfg.pass_env)
            || matches(k, CREDENTIALS, CREDENTIAL_PREFIXES, &cfg.credential_env)
    })
}

/// Forge token variables (never passed to agents or verification).
const FORGE_TOKENS: &[&str] = &[
    "SCRIPTURE_GITHUB_TOKEN",
    "GITHUB_TOKEN",
    "GH_TOKEN",
    "ACTIONS_RUNTIME_TOKEN",
    "ACTIONS_ID_TOKEN_REQUEST_TOKEN",
];

fn looks_secret(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    [
        "KEY",
        "TOKEN",
        "SECRET",
        "PASSWORD",
        "PASSWD",
        "CREDENTIAL",
        "AUTH",
    ]
    .iter()
    .any(|w| n.contains(w))
}

/// Values of every credential this process holds: model credentials (as passed to
/// agents) and forge tokens. Outgoing artefacts, pushes and PR text are scanned for
/// them (sync model §8.7). Only secret-looking names count, so paths and regions in
/// `credential_env` don't cause false positives.
pub fn secret_values(cfg: &AgentConfig) -> Vec<String> {
    let mut out: Vec<String> = std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .filter(|(k, _)| {
            FORGE_TOKENS.contains(&k.as_str())
                || (looks_secret(k)
                    && matches(k, CREDENTIALS, CREDENTIAL_PREFIXES, &cfg.credential_env))
        })
        .map(|(_, v)| v)
        .filter(|v| v.len() >= 8)
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_rules() {
        let extra = vec!["MY_TOOL_*".to_string(), "EXACT".to_string()];
        assert!(matches("PATH", BASE, BASE_PREFIXES, &[]));
        assert!(matches("LC_ALL", BASE, BASE_PREFIXES, &[]));
        assert!(!matches("GITHUB_TOKEN", BASE, BASE_PREFIXES, &extra));
        assert!(!matches("SSH_AUTH_SOCK", BASE, BASE_PREFIXES, &extra));
        assert!(matches("MY_TOOL_HOME", BASE, BASE_PREFIXES, &extra));
        assert!(matches("EXACT", BASE, BASE_PREFIXES, &extra));
        assert!(!matches("EXACTLY", BASE, BASE_PREFIXES, &extra));
        assert!(matches(
            "ANTHROPIC_API_KEY",
            CREDENTIALS,
            CREDENTIAL_PREFIXES,
            &[]
        ));
        assert!(matches(
            "CLAUDE_CODE_OAUTH_TOKEN",
            CREDENTIALS,
            CREDENTIAL_PREFIXES,
            &[]
        ));
    }

    #[test]
    fn real_environment_split() {
        // SAFETY: tests in this module are the only writers of these variables.
        unsafe {
            std::env::set_var("ANTHROPIC_API_KEY", "sk-test");
            std::env::set_var("GITHUB_TOKEN", "ghs-test");
            std::env::set_var("SSH_AUTH_SOCK", "/tmp/agent.sock");
        }
        let cfg = AgentConfig::default();
        let v = verification_env(&cfg);
        let a = agent_env(&cfg);
        assert!(v.get("ANTHROPIC_API_KEY").is_none());
        assert!(v.get("GITHUB_TOKEN").is_none() && a.get("GITHUB_TOKEN").is_none());
        assert!(v.get("SSH_AUTH_SOCK").is_none() && a.get("SSH_AUTH_SOCK").is_none());
        assert_eq!(
            a.get("ANTHROPIC_API_KEY")
                .map(|s| s.to_string_lossy().into_owned())
                .as_deref(),
            Some("sk-test")
        );
        assert!(a.names().contains(&"ANTHROPIC_API_KEY".to_string()));
        // SAFETY: as above.
        unsafe {
            std::env::set_var("ANTHROPIC_API_KEY", "sk-test-0123456789");
            std::env::set_var("GITHUB_TOKEN", "ghs-test-0123456789");
            std::env::set_var("CLAUDE_CODE_SCRATCH_DIR", "/not/a/secret/path");
        }
        let secrets = secret_values(&cfg);
        assert!(secrets.contains(&"sk-test-0123456789".to_string()));
        assert!(secrets.contains(&"ghs-test-0123456789".to_string()));
        assert!(
            !secrets.iter().any(|s| s.contains("/not/a/secret")),
            "credential-prefixed names that don't look secret aren't scanned for"
        );
    }
}
