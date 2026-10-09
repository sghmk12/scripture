---
kind: interface
code: [crates/scripture-cli/src/forge/mod.rs, crates/scripture-cli/src/forge/fake.rs]
---

# Forge

The seam between Scripture and a code-hosting platform.

## Contract

```rust
pub struct PullRequest { pub number: u64, pub url: String, pub head: String, pub base: String, pub title: String, pub body: String, pub open: bool, pub merged: bool, pub closed_at: Option<String>, pub labels: Vec<String> }
pub struct NewPullRequest { pub title: String, pub head: String, pub base: String, pub body: String }
pub trait Forge {
    fn repo_slug(&self) -> String;
    fn default_branch(&self) -> Result<String>;
    fn find_open_pr(&self, head: &str) -> Result<Option<PullRequest>>;
    fn find_last_closed_pr(&self, head: &str) -> Result<Option<PullRequest>>;   // by closed_at
    fn create_pr(&self, pr: &NewPullRequest) -> Result<PullRequest>;
    fn update_pr(&self, number: u64, title: Option<&str>, body: Option<&str>, close: bool) -> Result<()>;
    fn add_labels(&self, number: u64, labels: &[String]) -> Result<()>;
    fn remove_label(&self, number: u64, label: &str) -> Result<()>;
    fn comment(&self, number: u64, body: &str) -> Result<()>;
    fn list_comments(&self, number: u64) -> Result<Vec<String>>;
    fn file_url(&self, rev: &str, path: &str) -> String;
}
pub fn forge_from_env(git: &Git) -> Result<Box<dyn Forge>>;
```

Implementations MUST:

- keep `find_*` and `list_comments` free of side effects;
- treat "already exists" (labels, reviewers) as success;
- never retry a create blindly. Re-query first.

Branch deletion is deliberately **not** a forge operation. It is a lease-protected
`git push` (sync model §8.5), so it can't race a human push.

The children of this entity are the GitHub forge and `FakeForge` (tests; JSON-file
backed; enabled by `SCRIPTURE_FORGE=fake:<path>` in debug builds only).
