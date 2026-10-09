---
kind: class
implements: [spec-format]
code: [crates/scripture-core/src/config.rs]
---

# Config

The in-memory model of `scripture.toml` with defaults applied, plus the merged **kind
registry**.

## Responsibilities

- Parse strictly. Unknown keys are errors that name the key.
- Check `version` before anything else, so newer formats get a helpful error.
- Apply the defaults of [spec format §7.1](../spec-format.md). The TOML block there is
  parsed in a contract test.
- Validate `requires` against the running version (semver range).
- Check that config paths (`code_root`, `instructions_file`, `template`) stay inside
  the repository (S027).
- Merge built-in kinds with `[kinds.*]`, field by field.

## Interface

```rust
pub const CONFIG_FILE: &str = "scripture.toml";
pub const FORMAT_VERSION: u32 = 1;
pub struct Config { version, requires, code_root, ignore, defaults, kinds, validation, sync, agent, guard, verify, github }
impl Config {
    pub fn parse(text: &str) -> Result<Config, ConfigError>;
    pub fn load(path: &Path) -> Result<Config, ConfigError>;
    pub fn default_toml() -> &'static str;                       // what `init` writes
    pub fn check_requires(&self, running: &str) -> Result<(), ConfigError>;
    pub fn kind_registry(&self) -> KindRegistry;
}
pub struct KindDef { pub name: String, pub description: String, pub required_sections: Vec<String>, pub implementable: bool, pub template: Option<String>, pub builtin: bool }
```

## Invariants

- `Config::parse(Config::default_toml()) == Config::default()`.

## Acceptance criteria

- [ ] `[agent] runer = "x"` fails, and the message mentions `runer`.
- [ ] `version = 2` fails with "requires a newer Scripture".
- [ ] `requires = ">=9"` fails on 0.1.0 with exit 2.
