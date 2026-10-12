---
kind: contract
owners: ["@sghmk12"]
---

# Spec format

**Normative.** Format version 1 of a Scripture workspace: what it looks like on disk
and how it is interpreted. Rationale is in [docs/plan/04](../docs/plan/04-spec-format.md)
and [ADR-0002](../docs/plan/decisions/0002-markdown-and-relative-links.md).

## Contract

### 1. Workspace layout

A **workspace** is the directory tree under a **spec root**: a directory containing
`scripture.toml`. By convention it is `scripture/` at the repository root.

```
<repo>/
  scripture/                ← spec root
    scripture.toml          ← configuration (marks the root)
    scripture.lock          ← sync state (managed by Scripture)
    .gitattributes          ← `* text=auto eol=lf`
    README.md               ← root entity (id: root)
    _templates/             ← optional per-kind templates for `scripture new`
    _agent.md               ← optional extra agent instructions
    billing/
      README.md             ← entity "billing"
      invoice.md            ← entity "billing/invoice"
      diagrams/flow.png     ← an asset, not an entity
```

#### 1.1 Discovery

Implementations MUST resolve the spec root in this order:

1. The `--root <dir>` flag, then `SCRIPTURE_ROOT`. The directory MUST contain
   `scripture.toml`.
2. Walk upward from the current directory. Stop after the repository root (the
   directory containing `.git`), or at the filesystem root when outside a repository.
   At each directory `D`, `D/scripture.toml` wins, then `D/scripture/scripture.toml`.
3. Inside a repository, search to depth 3 for `scripture.toml`, skipping hidden,
   `target` and `node_modules` directories. Exactly one match is the root. More than
   one is an error that asks for `--root`.

#### 1.2 Enumeration

- Inside a git repository, spec files are enumerated with `git ls-files -z --cached
  --others --exclude-standard -- <spec root>`, then filtered to files that exist on
  disk. This gives git's own view of each path: exact case and Unicode form, the same
  on every platform. Outside a repository, the tree is walked.
- Every `**/*.md` file is an **entity file** except paths with a segment beginning with
  `.` or `_`, and paths matching `ignore`.
- Files are inspected with `lstat`. **Symbolic links are never followed.** A symlink
  under the spec root is **S022 symlink** (error).
- Non-Markdown files are **assets**.
- Reserved top-level names: `scripture.toml`, `scripture.lock`, `.gitattributes`.

#### 1.3 Encoding and line endings

- Entity files MUST be UTF-8 (otherwise S017 invalid-encoding).
- A leading UTF-8 BOM is ignored for parsing. It is kept for hashing, because git
  stores it.
- The spec root MUST contain `.gitattributes` with `* text=auto eol=lf`. CRLF is
  normalised to LF before hashing (§7.2).
- `check` reports **S026 digest-mismatch** (warning) when a tracked, unmodified entity
  file's normalised digest differs from its index blob. This happens when CRLF content
  was committed before the attributes existed, or under LFS/filter/encoding
  attributes. The hint is `git add --renormalize`.

### 2. Identity

- **Pinned id:** frontmatter `id`.
- **Derived id:** the path relative to the spec root with `.md` stripped. A final
  `README` or `index` segment is dropped, which makes the file the *folder entity* of
  its directory. The spec root's own folder entity has id `root`.
- Ids are **NFC-normalised** and case-sensitive.

| Path | Id |
|------|----|
| `README.md` / `index.md` | `root` |
| `billing/README.md` / `billing/index.md` | `billing` |
| `billing/invoice.md` | `billing/invoice` |

- An id MUST be non-empty. It MUST NOT contain whitespace, `\`, `#`, `?` or `:`, empty
  segments, or `.`/`..` segments. Violations are **S013 invalid-id** (error).
- `root` is reserved for the spec root's folder entity. Any other entity whose
  pinned or derived id is `root` is S013.
- Duplicate ids are **S003 duplicate-id** (error). So are a file and a folder entity
  with the same id, e.g. `billing.md` + `billing/README.md`.
- Two ids, or two paths, that differ only by case or Unicode normalisation are
  **S021 case-collision** (error).
- Ids SHOULD be lowercase kebab-case.

### 3. Entity files

#### 3.1 Frontmatter

Frontmatter is optional. When present it is the first thing in the file:

- a line that is exactly `---`;
- YAML that MUST decode to a mapping;
- a line that is exactly `---` or `...`.

An unterminated block is not frontmatter, and the file reports **S001**. Invalid YAML
or wrongly-typed fields are **S001 invalid-frontmatter** (error). The entity still
loads with defaults so it can be viewed, but it is not syncable.

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `id` | string | derived | Stable identity |
| `kind` | string | `defaults.kind` (`module`) | Entity kind (§4) |
| `title` | string | first H1, else title-cased last id segment | Display name |
| `summary` | string | first paragraph after the H1 (≤ 280 chars) | One-line description |
| `status` | `draft` \| `active` \| `deprecated` | `active` | Lifecycle (§3.3) |
| `extends` | ref \| [ref] | `[]` | Inheritance (§5) |
| `implements` | ref \| [ref] | `[]` | Contracts realised (§5) |
| `uses` | ref \| [ref] | `[]` | Dependencies (§5) |
| `code` | glob \| [glob] | `[]` | Implementation locations, relative to the code root |
| `owners`, `tags` | string \| [string] | `[]` | Free-form |

- A scalar is accepted wherever a list is.
- Unknown keys are preserved, shown in the GUI and given to agents, but never change
  sync semantics.
- An unknown key within edit distance 2 of a known key is **S018
  suspicious-frontmatter-key** (warning).

#### 3.2 Body

The body is GitHub-flavoured Markdown: CommonMark plus tables, task lists,
strikethrough, autolinks and footnotes.

- The first H1 is the title. A missing title is **S007** (warning).
- **Sections** start at headings of level 2 and deeper. A section's **key** is its
  heading path, with inline markup removed and whitespace collapsed, joined with
  ` › `. Duplicate keys get ` (2)`, ` (3)`… suffixes in document order.
- **Anchors** are GitHub-compatible heading slugs:
  - lowercase;
  - characters other than letters, digits, spaces, `-` and `_` are removed;
  - spaces become `-`;
  - duplicates get `-1`, `-2`… suffixes.

  An entity link whose anchor matches no slug in its target is **S025 broken-anchor**
  (warning).

#### 3.3 Status

| Status | Meaning | Synced |
|--------|---------|--------|
| `draft` | Work in progress | No |
| `active` | Desired state of the code | Yes |
| `deprecated` | Still desired. Agents SHOULD add idiomatic deprecation markers | Yes |

An invalid status is **S009** (error). The entity is treated as **draft**: unclear
intent is never synced.

### 4. Kinds

The registry is the built-in set below, merged with `[kinds.*]` from config. Config
wins per field.

| Kind | OO analogue | Required sections | Implementable |
|------|-------------|-------------------|---------------|
| `system` | Bounded context, application | Purpose | no |
| `module` | Package, namespace, crate | — | no |
| `class` | Class, struct with behaviour | Responsibilities | no |
| `interface` | Interface, trait, protocol | Contract | yes |
| `utility` | Free functions, helpers | — | no |
| `data` | Value object, schema, DTO | Fields | no |
| `service` | Process, worker, integration | Responsibilities | no |
| `api` | Endpoint / RPC surface | — | no |
| `event` | Message, domain event | — | no |

- An unknown kind is **S002**: a warning, or an error with `validation.strict_kinds`.
- A missing required H2 (matched case-insensitively) is **S008** (warning).

### 5. Relationships

| Relationship | Declared by | Meaning | Constraints | Impact of a change to the target |
|--------------|-------------|---------|-------------|----------------------------------|
| contains | folders | Parent is the nearest ancestor folder entity | — | none |
| extends | `extends:` | is-a | Same kind SHOULD hold (S011, warning); no cycles (S006) | all descendants |
| implements | `implements:` | realises a contract | Target kind SHOULD be implementable (S011, warning) | all implementors |
| uses | `uses:` | depends on | — | direct dependents (non-cosmetic changes only) |
| references | body links | mentions | — | none |

#### 5.1 Containment

The parent of entity `E` is the folder entity of the nearest *ancestor* directory that
has one. A folder entity's parent comes from the directory above its own. `root` has
no parent. Entities with no ancestor folder entity have `root` as their parent, when
`root` exists.

#### 5.2 Refs

A ref in `extends`, `implements` or `uses` is resolved in one of three ways:

- **Path ref.** It starts with `./`, `../` or `/`, or ends with `.md` or `/`. It is
  resolved like a Markdown link (§6) and MUST land on an entity file or folder.
- **Absolute id.** It contains `/`, or is `root`. It is matched exactly.
- **Bare name.** Anything else (a single segment) resolves like OO name lookup. The
  declaring **file's** directory is tried first (for a folder entity, its own
  directory), then each enclosing directory outward, then the top level. If more than
  one candidate exists, the innermost wins, and the rest are reported as
  **S023 shadowed-ref** (warning).

An unresolved ref is **S004 broken-relation** (error). A ref to itself is **S012**
(warning). A ref from an active entity to a draft is **S019** (info).

### 6. Links

Every Markdown link form (inline, reference, autolink, image) is classified as
follows:

| Target | Class |
|--------|-------|
| Has a URL scheme (2+ chars, e.g. `https:`) | External (never validated) |
| `#anchor` | Anchor in the same entity |
| Relative, or `/`-prefixed (repository-root relative, as on GitHub) | Resolved to a repository path, then: |
| → an entity file inside the spec root | Entity link (anchor kept) |
| → a directory inside the spec root with a folder entity | Entity link |
| → any other path inside the repository | File link (code or asset) |
| → outside the repository | **S015 link-escapes-repo** (error) |

- Targets are percent-decoded, and `?query` is dropped.
- Spec-internal targets resolve against the in-memory path index only. Code targets
  are checked **case-exactly**.
- A missing target is **S005 broken-link**: a warning, or an error with
  `validation.strict_links`. Code links of entities that are pending `added` are info.

### 7. Configuration and lock

#### 7.1 `scripture.toml`

Every key is optional. Unknown keys are errors that name the key. Paths are relative
to the spec root, and MUST stay inside the repository with no symlink components
(otherwise **S027 config-path-escapes**, an error). Enum values are lowercase or
kebab-case strings.

```toml
version = 1                        # format version
requires = ""                      # semver range of Scripture versions, e.g. ">=0.1, <0.2"
code_root = ".."
ignore = []

[defaults]
kind = "module"

[kinds.command]                    # add or override kinds
description = "A CLI command"
required_sections = ["Usage", "Behavior"]
implementable = false
template = "_templates/command.md"

[validation]
strict_kinds = false
strict_links = false

[sync]
removals = "implement"             # "implement" | "report"
cosmetic = "auto-lock"             # "auto-lock" | "implement"
group_by = "update"                # "update" | "system" | "single" (sync model §8.1)
max_changes = 25                   # large-change guard: total actionable changes per run

[agent]
runner = "claude"                  # "claude" | "command" | "print"
instructions = ""
instructions_file = ""             # e.g. "_agent.md"
timeout_secs = 1800
fix_attempts = 1
pass_env = []                      # extra env var names (or prefixes ending in *) passed to agent + verify
credential_env = []                # extra env var names passed to the agent only
max_prompt_bytes = 400000
max_run_budget_usd = 25.0          # across a whole apply/reconcile run (claude runner)

[agent.claude]
binary = "claude"
model = ""
permission_mode = "dontAsk"
allowed_tools = ["Read", "Glob", "Grep", "Edit", "Write"]   # Bash(<verify cmd>) rules are added
extra_args = []
max_turns = 100
max_budget_usd = 10.0              # per invocation; 0 = no cap
bare = "auto"                      # "auto" (bare when ANTHROPIC_API_KEY is set) | "always" | "never"
sandbox = "off"                    # "off" | "on" | "required" (Claude Code sandbox; Linux needs bubblewrap)

[agent.command]
argv = []                          # placeholders: {prompt_file} {system_file} {report_file} {workdir} {run_dir}
stdin = false

[guard]
protected_paths = []               # added to the built-in list

[verify]
commands = []
timeout_secs = 900

[github]
base = ""                          # default: the repository default branch
branch_prefix = "scripture/"       # MUST be non-empty
labels = ["scripture"]
reviewers = []
bot_name = "github-actions[bot]"
bot_email = "41898282+github-actions[bot]@users.noreply.github.com"
bot_login = ""                     # GitHub App mode: "<app-slug>[bot]"; overrides bot_name/bot_email
max_groups_per_run = 5
max_regenerations = 2
max_diff_bytes = 20000000
stale_after_hours = 24             # publish fails for groups stuck untracked this long (0: off)
```

`requires`, when set, MUST be satisfied by the running Scripture version (exit 2
otherwise). An unsupported `version` is a hard error.

#### 7.2 `scripture.lock`

```toml
# scripture.lock — managed by Scripture. Do not edit by hand; use `scripture lock`.
version = 1

[entities]
"billing" = { digest = "a94a8fe5ccb19ba61c4c0873d391e987982fbbd3", path = "billing/README.md" }
"billing/invoice" = { digest = "3b18e512dba79e4c8300dd08aeb37f8e728b8dad", path = "billing/invoice.md", code = ["src/billing/invoice.rs"] }

"root" = { digest = "…", path = "README.md" }
```

- `digest` is the git blob id (SHA-1, 40 lowercase hex) of the file's bytes after
  CRLF→LF normalisation: `sha1("blob " + len + "\0" + bytes)`.
- `path` is the spec path at lock time. `code` holds optional hints, which Scripture
  validates.
- **Canonical layout (writers MUST produce it):**
  - the header comment, `version = 1`, a blank line, then `[entities]`;
  - one inline table per entity, sorted by **(group, id)** (group as defined in the
    [sync model](./sync-model.md));
  - a single blank line between groups;
  - TOML basic strings, with `"`, `\` and control characters escaped and non-ASCII left
    as UTF-8;
  - LF endings and a trailing newline.
- Readers MUST accept any valid TOML with this schema.
- An unparseable lock is **S020 invalid-lock** (error).
- Repositories using the SHA-256 object format are rejected in v1.

### 8. Templates

`scripture new <kind> <id>` writes `<id>.md` (or `<id>/README.md` with `--folder`)
from `_templates/<kind>.md`, the kind's `template`, or the built-in template.
Placeholders:

- `{{id}}`;
- `{{name}}` (the last id segment);
- `{{title}}` (the title-cased name);
- `{{kind}}`.

Files are created `status: draft` unless `--active` is given.

### 9. Versioning

`version` in `scripture.toml` and `scripture.lock` identifies the format. Additive
changes (new optional keys, new diagnostics) don't bump it. Breaking changes do, and
come with `scripture migrate`. Readers MUST reject versions they don't understand.

## Diagnostic codes

The registry is [core/diagnostic](./core/diagnostic.md). Codes are never reused.

## Acceptance criteria

- [ ] The TOML block in §7.1 parses with `Config::parse` (doc test in `scripture-core`).
- [ ] Every rule above has a unit test referencing its section number.
