//! Headless UI tests for `scripture-desktop` (egui_kittest + AccessKit queries).
//!
//! Each test writes a small workspace into a temp dir, launches the real app (loader
//! thread, watcher and all) in a kittest harness, and drives it through AccessKit.
//! PNG snapshots of Docs mode (light and dark) and Graph mode are written to
//! `tests/snapshots/` and compared on later runs (`UPDATE_SNAPSHOTS=force` to refresh).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, Key, Modifiers, PointerButton, accesskit::Role};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::{Harness, SnapshotOptions};
use scripture_desktop::sets::{RunError, RunOutput, SetsRunner, SetsStatus, Unavailable};
use scripture_desktop::state::Mode;
use scripture_desktop::views::changes::UNGROUPED_TITLE;
use scripture_desktop::{ScriptureApp, StartOptions};

const README: &str = "\
---
kind: system
owners: [\"@acme\"]
---

# Acme

Acme is a small test workspace.

- Go to [Billing](./billing/README.md).
- Jump to [invoice methods](./billing/invoice.md#methods).
- Read the [library code](./src/lib.rs#L2).
- This one is [missing](./missing.md).
- Visit [the website](https://example.com/acme).
- Skip to the [notes](#notes) below.

## Background

{FILLER}

## Notes

Plain text here.

{FILLER}
";

const BILLING: &str = "\
---
kind: module
tags: [money]
---

# Billing

Handles money for Acme. See the [invoice](./invoice.md).
";

const INVOICE: &str = "\
---
kind: class
extends: [../core/entity.md]
uses: [ghost]
---

# Invoice

An invoice issued to a customer.

![diagram](./diagram.png)

## Background

{FILLER}

## Fields

| Name | Type |
|------|------|
| `total` | `Money` |

## Methods

### finalize()

Locks the invoice. Back to [billing](./README.md).

{FILLER}
";

const CORE: &str = "---\nkind: module\n---\n\n# Core\n\nShared building blocks.\n";
const ENTITY: &str = "---\nkind: interface\n---\n\n# Entity\n\nAnything with an id.\n\n## Contract\n\nHas an `id`.\n";

/// Enough paragraphs to push later headings below the fold.
fn filler() -> String {
    (1..=24)
        .map(|i| format!("Background paragraph number {i}, long enough to take a line.\n\n"))
        .collect()
}

fn readme() -> String {
    README.replace("{FILLER}", &filler())
}

fn invoice() -> String {
    INVOICE.replace("{FILLER}", &filler())
}

fn invoice_short() -> String {
    INVOICE
        .replace("## Background\n\n{FILLER}\n", "")
        .replace("{FILLER}\n", "")
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

fn fixture() -> Fixture {
    fixture_with(true)
}

/// `long`: pad entities so that later headings start below the fold.
fn fixture_with(long: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    // A stable directory name keeps the workspace name (and snapshots) deterministic.
    let root = dir.path().join("acme");
    let write = |rel: &str, text: &str| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write("scripture.toml", "version = 1\ncode_root = \".\"\n");
    write("README.md", &readme());
    write("billing/README.md", BILLING);
    write(
        "billing/invoice.md",
        &if long { invoice() } else { invoice_short() },
    );
    write("core/README.md", CORE);
    write("core/entity.md", ENTITY);
    write("src/lib.rs", "// code\npub fn f() {}\n");
    let diagram = image::RgbaImage::from_fn(180, 60, |x, y| {
        image::Rgba([(40 + x) as u8, (90 + y * 2) as u8, 200, 255])
    });
    diagram.save(root.join("billing/diagram.png")).unwrap();
    Fixture { _dir: dir, root }
}

type Opened = Arc<Mutex<Vec<(PathBuf, Option<u32>)>>>;

/// A `scripture sets` runner with a canned result; also counts its calls. Tests never
/// run an installed CLI.
fn canned_sets(result: Result<RunOutput, RunError>) -> (SetsRunner, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    let runner: SetsRunner = Arc::new(move |_req| {
        c.fetch_add(1, Ordering::SeqCst);
        result.clone()
    });
    (runner, calls)
}

fn harness_with(
    root: &Path,
    theme: egui::Theme,
    opened: Option<Opened>,
) -> Harness<'static, ScriptureApp> {
    harness_full(root, theme, opened, canned_sets(Err(RunError::NotFound)).0)
}

fn harness_with_sets(root: &Path, sets: SetsRunner) -> Harness<'static, ScriptureApp> {
    harness_full(root, egui::Theme::Light, None, sets)
}

fn harness_full(
    root: &Path,
    theme: egui::Theme,
    opened: Option<Opened>,
    sets: SetsRunner,
) -> Harness<'static, ScriptureApp> {
    let opener = opened.map(|log| {
        let f: scripture_desktop::Opener =
            Arc::new(move |p: &Path, line| log.lock().unwrap().push((p.to_path_buf(), line)));
        f
    });
    let opts = StartOptions {
        path: Some(root.to_path_buf()),
        opener,
        sets_runner: Some(sets),
        ..Default::default()
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1100.0, 720.0))
        .with_theme(theme)
        .with_max_steps(400)
        .build_eframe(move |cc| ScriptureApp::new(cc, opts));
    wait_until(&mut h, "the first snapshot", |a| a.has_snapshot());
    h
}

fn harness(root: &Path) -> Harness<'static, ScriptureApp> {
    harness_with(root, egui::Theme::Light, None)
}

/// Steps the harness (sleeping, so background threads can work) until `f` holds.
fn wait_until(h: &mut Harness<'_, ScriptureApp>, what: &str, f: impl Fn(&ScriptureApp) -> bool) {
    let start = Instant::now();
    loop {
        h.step();
        if f(h.state()) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
    h.run_ok();
}

fn current(h: &Harness<'_, ScriptureApp>) -> (String, Option<String>) {
    let loc = h
        .state()
        .state()
        .current()
        .expect("a current location")
        .clone();
    (loc.id.to_string(), loc.anchor)
}

fn has_label_containing(h: &Harness<'_, ScriptureApp>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// The first node (in tree order) with this role and label.
fn first<'h>(
    h: &'h Harness<'_, ScriptureApp>,
    role: Role,
    label: &'h str,
) -> egui_kittest::Node<'h> {
    h.get_all_by_role_and_label(role, label).next().unwrap()
}

/// Clicks a node and runs until idle. Links are matched among `Link` and `Label`
/// roles (egui exposes hyperlinks as labels).
fn click(h: &mut Harness<'_, ScriptureApp>, role: Role, label: &str) {
    if role == Role::Link {
        link(h, label).click();
    } else {
        first(h, role, label).click();
    }
    h.run();
}

fn link<'h>(h: &'h Harness<'_, ScriptureApp>, label: &'h str) -> egui_kittest::Node<'h> {
    h.get_all_by(move |n| {
        matches!(n.role(), Role::Link | Role::Label) && n.label().as_deref() == Some(label)
    })
    .next()
    .unwrap()
}

fn type_text(h: &mut Harness<'_, ScriptureApp>, text: &str) {
    h.event(egui::Event::Text(text.to_string()));
    h.run();
}

#[test]
fn docs_renders_header_body_and_footer() {
    let fx = fixture();
    let h = harness(&fx.root);
    assert_eq!(current(&h).0, "root");
    // Body (egui_commonmark) and header card.
    assert!(has_label_containing(&h, "Acme is a small test workspace."));
    link(&h, "Billing");
    assert!(
        has_label_containing(&h, "README.md"),
        "spec path in the header"
    );
    assert!(has_label_containing(&h, "@acme"), "owners in the header");
    // Top bar: mode tabs with the pending count (empty lock → 5 added).
    assert!(h.query_by_label("Changes (5)").is_some());
    // Status bar: diagnostic counts summary.
    assert!(has_label_containing(&h, "warning"));
}

#[test]
fn entity_link_navigates_and_history_works() {
    let fx = fixture();
    let mut h = harness(&fx.root);
    click(&mut h, Role::Link, "Billing");
    assert_eq!(current(&h).0, "billing");
    assert!(has_label_containing(&h, "Handles money for Acme."));
    assert!(h.state().state().nav.as_ref().unwrap().can_back());

    // Header chips and footer: billing has children and tags.
    assert!(has_label_containing(&h, "#money"));

    // ⌘[ / Ctrl+[ goes back.
    h.key_press_modifiers(Modifiers::COMMAND, Key::OpenBracket);
    h.run();
    assert_eq!(current(&h).0, "root");

    // The toolbar forward button goes forward again.
    h.get_by_label("⏵").click();
    h.run();
    assert_eq!(current(&h).0, "billing");

    // Alt+← goes back; mouse button 5 (Extra2) goes forward.
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowLeft);
    h.run();
    assert_eq!(current(&h).0, "root");
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: egui::pos2(500.0, 400.0),
            button: PointerButton::Extra2,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run();
    assert_eq!(current(&h).0, "billing");

    // A link inside the second entity navigates further.
    click(&mut h, Role::Link, "invoice");
    assert_eq!(current(&h).0, "billing/invoice");
    // Relation chips: resolved `extends` is clickable, unresolved `uses` is shown.
    assert!(h.query_by_label("ghost").is_some());
    click(&mut h, Role::Button, "Entity");
    assert_eq!(current(&h).0, "core/entity");
}

#[test]
fn anchor_link_navigates_to_the_heading() {
    let fx = fixture();
    let mut h = harness(&fx.root);
    click(&mut h, Role::Link, "invoice methods");
    assert_eq!(
        current(&h),
        ("billing/invoice".to_string(), Some("methods".to_string()))
    );
    // The heading was scrolled to the top of the content area (it is far below the
    // fold without scrolling).
    let top = heading_top(&h, "Methods");
    assert!(top < 160.0, "Methods heading at y={top}");
    // An in-page anchor link scrolls within the entity, without a history entry.
    h.key_press_modifiers(Modifiers::COMMAND, Key::OpenBracket);
    h.run();
    assert_eq!(current(&h).0, "root");
    assert!(
        heading_top(&h, "Notes") > 720.0,
        "Notes starts below the fold"
    );
    click(&mut h, Role::Link, "notes");
    h.run();
    let top = heading_top(&h, "Notes");
    assert!(top < 160.0, "Notes heading at y={top}");
    assert_eq!(current(&h).0, "root");
    assert!(
        h.state().state().nav.as_ref().unwrap().can_forward(),
        "history unchanged"
    );
}

/// Screen y of a rendered heading (by its text).
fn heading_top(h: &Harness<'_, ScriptureApp>, text: &str) -> f32 {
    h.query_all_by_label(text)
        .next()
        .unwrap_or_else(|| panic!("no `{text}` label"))
        .rect()
        .top()
}

#[test]
fn file_external_and_broken_links() {
    let fx = fixture();
    let opened: Opened = Arc::default();
    let mut h = harness_with(&fx.root, egui::Theme::Light, Some(opened.clone()));

    // File link: opened via the opener (editor template / OS handler), no navigation.
    click(&mut h, Role::Link, "library code");
    assert_eq!(current(&h).0, "root");
    let log = opened.lock().unwrap().clone();
    assert_eq!(log.len(), 1, "{log:?}");
    assert!(log[0].0.ends_with("src/lib.rs"), "{log:?}");
    assert_eq!(log[0].1, Some(2), "#L2 fragment becomes the line");

    // Broken link: struck through, the reason as its tooltip; clicking does nothing
    // except show the reason.
    link(&h, "missing").hover();
    h.run();
    assert!(
        has_label_containing(&h, "is not an entity"),
        "tooltip with the reason"
    );
    click(&mut h, Role::Link, "missing");
    assert!(
        !h.output()
            .platform_output
            .commands
            .iter()
            .any(|c| matches!(c, egui::OutputCommand::OpenUrl(_))),
        "broken links never open anything"
    );
    assert_eq!(current(&h).0, "root");
    assert!(
        has_label_containing(&h, "Broken link"),
        "toast explains the broken link"
    );
    assert_eq!(opened.lock().unwrap().len(), 1);

    // External link: left to egui, which asks the platform to open the URL.
    link(&h, "the website").click();
    h.step();
    let opened_url = h.output().platform_output.commands.iter().any(
        |c| matches!(c, egui::OutputCommand::OpenUrl(u) if u.url == "https://example.com/acme"),
    );
    assert!(opened_url, "external links open in the browser");
    assert_eq!(current(&h).0, "root");
}

#[test]
fn quick_open_finds_and_opens() {
    let fx = fixture();
    let mut h = harness(&fx.root);
    h.key_press_modifiers(Modifiers::COMMAND, Key::P);
    h.run();
    assert!(h.state().state().quick_open.is_some());
    type_text(&mut h, "binv");
    h.key_press(Key::Enter);
    h.run();
    assert!(h.state().state().quick_open.is_none());
    assert_eq!(current(&h).0, "billing/invoice");

    // Esc closes without navigating.
    h.key_press_modifiers(Modifiers::COMMAND, Key::P);
    h.run();
    h.key_press(Key::Escape);
    h.run();
    assert!(h.state().state().quick_open.is_none());
    assert_eq!(current(&h).0, "billing/invoice");
}

#[test]
fn reload_on_file_change_keeps_selection_and_handles_removal() {
    let fx = fixture();
    let mut h = harness(&fx.root);
    click(&mut h, Role::Link, "invoice methods");
    assert_eq!(current(&h).0, "billing/invoice");
    let first_gen = h.state().state().snapshot.as_ref().unwrap().generation;
    // File-system watchers (FSEvents in particular) arm asynchronously.
    std::thread::sleep(Duration::from_millis(500));

    // Editing the selected file reloads it in place (selection kept by id).
    std::fs::write(
        fx.root.join("billing/invoice.md"),
        invoice().replace("An invoice issued", "A revised invoice issued"),
    )
    .unwrap();
    wait_until(&mut h, "the edited text", |a| {
        a.state()
            .snapshot
            .as_ref()
            .is_some_and(|s| s.generation > first_gen)
            && a.state()
                .snapshot
                .as_ref()
                .unwrap()
                .ws
                .get("billing/invoice")
                .unwrap()
                .source
                .contains("revised")
    });
    assert!(has_label_containing(&h, "A revised invoice issued"));
    assert_eq!(current(&h).0, "billing/invoice");

    // Deleting it selects the parent and shows a toast.
    std::fs::remove_file(fx.root.join("billing/invoice.md")).unwrap();
    wait_until(&mut h, "the removal", |a| {
        a.state()
            .snapshot
            .as_ref()
            .is_some_and(|s| s.ws.get("billing/invoice").is_none())
    });
    assert_eq!(current(&h).0, "billing");
    assert!(has_label_containing(&h, "was removed"));
    // History no longer contains the removed entity.
    let nav = h.state().state().nav.as_ref().unwrap();
    assert!(
        nav.entries()
            .iter()
            .all(|l| l.id.as_str() != "billing/invoice")
    );
}

#[test]
fn diagnostics_panel_toggles_and_navigates() {
    let fx = fixture();
    let mut h = harness(&fx.root);
    click(&mut h, Role::Link, "Billing");
    assert_eq!(current(&h).0, "billing");
    let snap = h.state().state().snapshot.clone().unwrap();
    assert!(snap.counts.warnings >= 1, "{:?}", snap.diagnostics);

    h.get_all_by_label_contains("warning")
        .next()
        .unwrap()
        .click();
    h.run();
    assert!(h.state().state().diagnostics_open);
    // The broken link in README.md is listed; clicking it navigates there.
    h.get_all_by_label_contains("S005").next().unwrap().click();
    h.run();
    assert_eq!(current(&h).0, "root");

    // Severity filter toggles hide rows.
    h.get_all_by_label_contains("Warnings (")
        .next()
        .unwrap()
        .click();
    h.run();
    assert!(!h.state().state().severity_filter.warnings);
}

#[test]
fn sidebar_filter_and_navigation() {
    let fx = fixture();
    let mut h = harness(&fx.root);
    // The root's children are visible in the tree (the sidebar comes first in tree order).
    click(&mut h, Role::Button, "Billing");
    assert_eq!(current(&h).0, "billing");
    h.get_by_role(Role::TextInput).click();
    h.run();
    type_text(&mut h, "entity");
    // Filtering shows Core (expanded) › Entity.
    assert!(
        h.query_all_by_role_and_label(Role::Button, "Core")
            .next()
            .is_some()
    );
    click(&mut h, Role::Button, "Entity");
    assert_eq!(current(&h).0, "core/entity");
}

#[test]
fn changes_and_graph_modes() {
    let fx = fixture();
    let mut h = harness(&fx.root);
    h.get_by_label("Changes (5)").click();
    h.run();
    assert_eq!(h.state().state().mode, Mode::Changes);
    assert!(has_label_containing(&h, "Added (5)"));
    // Additions have no previous version; the detail shows the semantic summary.
    assert!(has_label_containing(&h, "added"));

    h.get_by_label("Graph").click();
    h.run();
    assert_eq!(h.state().state().mode, Mode::Graph);
    // The layout animates, then settles and stops requesting repaints.
    wait_until(&mut h, "the layout to settle", |a| !a.graph_animating());
    let frames = h.state().frames();
    h.run();
    assert!(
        h.state().frames() - frames <= 2,
        "no continuous repaint once settled"
    );
}

#[test]
fn start_screen_without_a_path() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(900.0, 600.0))
        .with_max_steps(50)
        .build_eframe(|cc| ScriptureApp::new(cc, StartOptions::default()));
    h.run();
    assert!(!h.state().has_snapshot());
    assert!(h.query_by_label("Open folder…").is_some());
    // Opening a workspace from the start screen loads it.
    let fx = fixture();
    h.state_mut().open(fx.root.clone());
    wait_until(&mut h, "the workspace", |a| a.has_snapshot());
    assert_eq!(current(&h).0, "root");
}

fn git(dir: &Path, args: &[&str]) -> bool {
    std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[test]
fn changes_view_diffs_against_git_history() {
    let fx = fixture();
    if !git(&fx.root, &["init", "-q", "-b", "main"]) {
        eprintln!("git is unavailable; skipping");
        return;
    }
    assert!(git(&fx.root, &["config", "user.email", "t@example.com"]));
    assert!(git(&fx.root, &["config", "user.name", "T"]));
    // Lock everything as implemented and commit, so locked blobs exist in history.
    let ws = scripture_core::Workspace::load(&fx.root).unwrap();
    let lock = scripture_core::status::lock_all(&ws, &scripture_core::Lockfile::default());
    lock.write(&ws.lock_path()).unwrap();
    assert!(git(&fx.root, &["add", "-A"]));
    assert!(git(&fx.root, &["commit", "-q", "-m", "init"]));
    // Edit a locked entity: rename a section and add a relation.
    let edited = invoice()
        .replace("## Methods", "## Operations")
        .replace("uses: [ghost]", "uses: [ghost, ../core/README.md]");
    std::fs::write(fx.root.join("billing/invoice.md"), edited).unwrap();

    let mut h = harness(&fx.root);
    let snap = h.state().state().snapshot.clone().unwrap();
    assert!(snap.git);
    assert_eq!(snap.status.changes.len(), 1, "{:?}", snap.status.changes);
    click(&mut h, Role::Button, "Changes (1)");
    assert!(has_label_containing(&h, "Modified (1)"));
    // The old blob is fetched lazily from the loader thread.
    wait_until(&mut h, "the old blob", |a| {
        a.state()
            .blob_cache
            .values()
            .any(|b| matches!(b, scripture_desktop::state::BlobState::Ready(Some(_))))
    });
    assert!(has_label_containing(&h, "+ Operations"), "section added");
    assert!(has_label_containing(&h, "- Methods"), "section removed");
    assert!(
        has_label_containing(&h, "+ uses ../core/README.md"),
        "relation added"
    );
    // "View entity" goes to Docs.
    click(&mut h, Role::Button, "View entity");
    assert_eq!(h.state().state().mode, Mode::Docs);
    assert_eq!(current(&h).0, "billing/invoice");
}

/// `scripture sets --format json` output for the fixture: billing's set has an open PR,
/// core's is waiting to be implemented; root and core/entity are in no set.
const SETS_JSON: &str = r#"[
  {
    "set": "3f2a1b9c0d1e",
    "branch": "scripture/sync/3f2a1b9c0d1e",
    "documents": ["billing", "billing/invoice", "legacy/exporter"],
    "updates": [
      {"sha": "3f2a1b9c0d1e2f3a4b5c6d7e8f9a0b1c2d3e4f5a", "subject": "Describe billing and invoices in far more detail than fits"},
      {"sha": "77aa88bb99cc00dd11ee22ff33aa44bb55cc66dd", "subject": "Invoice methods"}
    ],
    "pr": {"number": 42, "url": "https://github.com/acme/acme/pull/42", "merge_state": "clean"},
    "status": "open: ready to merge",
    "added_in_a_later_cli": true
  },
  {
    "set": "9c0d1e2f3a4b",
    "branch": "scripture/sync/9c0d1e2f3a4b",
    "documents": ["core"],
    "updates": [{"sha": "9c0d1e2f3a4b5c6d7e8f9a0b1c2d3e4f5a6b7c8d", "subject": "Add the core module"}],
    "pr": null,
    "status": "pending: waiting to be implemented"
  }
]"#;

fn sets_ok(json: &str) -> Result<RunOutput, RunError> {
    Ok(RunOutput {
        success: true,
        stdout: json.as_bytes().to_vec(),
        stderr: vec![],
    })
}

/// A row of the Changes list: its title and change marker (`A` for added).
fn change_row<'h>(h: &'h Harness<'_, ScriptureApp>, title: &str) -> egui_kittest::Node<'h> {
    let label = format!("{title} A");
    h.get_all_by(move |n| n.role() == Role::Button && n.label().as_deref() == Some(&label))
        .next()
        .unwrap_or_else(|| panic!("no `{title}` row in the Changes list"))
}

fn change_row_top(h: &Harness<'_, ScriptureApp>, title: &str) -> f32 {
    change_row(h, title).rect().top()
}

fn label_top(h: &Harness<'_, ScriptureApp>, text: &str) -> f32 {
    h.query_all_by_label_contains(text)
        .next()
        .unwrap_or_else(|| panic!("no label containing `{text}`"))
        .rect()
        .top()
}

#[test]
fn changes_view_groups_pending_changes_by_change_set() {
    let fx = fixture();
    if !git(&fx.root, &["init", "-q", "-b", "main"]) {
        eprintln!("git is unavailable; skipping");
        return;
    }
    // The command blocks until released, like a slow fetch: the UI keeps working.
    let (gate_tx, gate_rx) = std::sync::mpsc::channel::<()>();
    let gate = Mutex::new(gate_rx);
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    let runner: SetsRunner = Arc::new(move |req| {
        assert!(req.spec_root.ends_with("acme"), "{req:?}");
        let _ = gate.lock().unwrap().recv();
        c.fetch_add(1, Ordering::SeqCst);
        sets_ok(SETS_JSON)
    });
    let mut h = harness_with_sets(&fx.root, runner);
    h.get_by_label("Changes (5)").click();
    h.run();
    assert_eq!(h.state().sets_status(), &SetsStatus::Checking);
    assert!(has_label_containing(&h, "Checking merge status…"));
    assert!(
        has_label_containing(&h, "Added (5)"),
        "the flat list meanwhile"
    );

    gate_tx.send(()).unwrap();
    wait_until(&mut h, "the merge status", |a| {
        matches!(a.sets_status(), SetsStatus::Ready(_))
    });
    // Set headers: short key, PR link, status line, spec updates (short sha + subject).
    assert_eq!(
        h.query_all_by_label("3f2a1b9").count(),
        2,
        "short set key, and the short sha of its first update"
    );
    assert!(has_label_containing(&h, "open: ready to merge"));
    assert!(h.query_by_label("77aa88b").is_some(), "short update sha");
    assert!(has_label_containing(&h, "Invoice methods"));
    assert!(
        has_label_containing(&h, "Describe billing and invoices in far more d…")
            && !has_label_containing(&h, "than fits"),
        "long subjects are truncated"
    );
    assert!(
        has_label_containing(&h, "legacy/exporter"),
        "set docs not pending here"
    );
    assert!(has_label_containing(
        &h,
        "pending: waiting to be implemented"
    ));
    assert!(has_label_containing(&h, &format!("{UNGROUPED_TITLE} (2)")));
    assert!(!has_label_containing(&h, "Added (5)"), "no flat list");
    assert!(!has_label_containing(&h, "Merge status unavailable"));

    // Each pending change sits under its set; the rest under the ungrouped heading.
    let set_a = label_top(&h, "open: ready to merge");
    let set_b = label_top(&h, "pending: waiting to be implemented");
    let ungrouped = label_top(&h, UNGROUPED_TITLE);
    let billing = change_row_top(&h, "Billing");
    let invoice = change_row_top(&h, "Invoice");
    let core = change_row_top(&h, "Core");
    let acme = change_row_top(&h, "Acme");
    let entity = change_row_top(&h, "Entity");
    assert!(
        set_a < billing && billing < invoice && invoice < set_b,
        "set A"
    );
    assert!(set_b < core && core < ungrouped, "set B");
    assert!(ungrouped < acme && ungrouped < entity, "ungrouped");
    // The first grouped row is shown in the detail by default.
    assert!(has_label_containing(&h, "billing/README.md"));
    first(&h, Role::Button, "View entity");

    // Selecting a grouped row works as before.
    change_row(&h, "Entity").click();
    h.run();
    assert_eq!(
        h.state()
            .state()
            .selected_change
            .as_ref()
            .map(|i| i.as_str()),
        Some("core/entity")
    );

    // The PR number is an external link: egui asks the platform to open the browser.
    link(&h, "#42").click();
    h.step();
    let opened_pr = h.output().platform_output.commands.iter().any(|c| {
        matches!(c, egui::OutputCommand::OpenUrl(u) if u.url == "https://github.com/acme/acme/pull/42")
    });
    assert!(opened_pr, "the PR link opens in the browser");
    h.run();

    // Reactive repaint: once the result is shown, nothing repaints on its own.
    let frames = h.state().frames();
    h.run();
    assert!(h.state().frames() - frames <= 2, "no continuous repaint");

    // An explicit reload runs the command once more; its rebuild does not add a run.
    assert_eq!(h.state().sets_runs(), 1);
    h.key_press_modifiers(Modifiers::COMMAND, Key::R);
    h.run();
    assert_eq!(h.state().sets_runs(), 2);
    gate_tx.send(()).unwrap();
    wait_until(&mut h, "the second result", |_| {
        calls.load(Ordering::SeqCst) == 2
    });
    std::thread::sleep(Duration::from_millis(100));
    h.run();
    assert_eq!(h.state().sets_runs(), 2);
    assert!(matches!(h.state().sets_status(), SetsStatus::Ready(_)));
}

#[test]
fn changes_view_falls_back_to_the_flat_list_when_merge_status_is_unavailable() {
    let fx = fixture();
    if !git(&fx.root, &["init", "-q", "-b", "main"]) {
        eprintln!("git is unavailable; skipping");
        return;
    }
    let no_token = "error: no GitHub token: set SCRIPTURE_GITHUB_TOKEN (or GITHUB_TOKEN / \
                    GH_TOKEN), or log in with `gh auth login`\n";
    let (runner, calls) = canned_sets(Ok(RunOutput {
        success: false,
        stdout: vec![],
        stderr: no_token.as_bytes().to_vec(),
    }));
    let mut h = harness_with_sets(&fx.root, runner);
    wait_until(&mut h, "the failed check", |a| {
        matches!(a.sets_status(), SetsStatus::Unavailable(_))
    });
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    h.get_by_label("Changes (5)").click();
    h.run();
    assert!(has_label_containing(
        &h,
        "Merge status unavailable: not signed in to GitHub (run `scripture sets` in a terminal to see why)"
    ));
    assert_eq!(
        h.query_all_by_label_contains("Merge status unavailable")
            .count(),
        1,
        "one line"
    );
    assert!(has_label_containing(&h, "Added (5)"), "today's flat list");
    assert!(!has_label_containing(&h, UNGROUPED_TITLE));
    assert!(
        h.query_all_by_role(Role::Window).next().is_none()
            && h.query_all_by_role(Role::Dialog).next().is_none(),
        "never a modal"
    );
    // The detail still shows the first change.
    assert!(has_label_containing(&h, "README.md"));

    // Not found and bad JSON fall back the same way.
    for (result, line) in [
        (
            Err(RunError::NotFound),
            "Merge status unavailable: scripture not found",
        ),
        (
            sets_ok("No change sets"),
            "Merge status unavailable: unexpected output",
        ),
    ] {
        let (runner, _) = canned_sets(result);
        let mut h = harness_with_sets(&fx.root, runner);
        wait_until(&mut h, "the failed check", |a| {
            matches!(a.sets_status(), SetsStatus::Unavailable(_))
        });
        h.get_by_label("Changes (5)").click();
        h.run();
        assert!(has_label_containing(&h, line), "{line}");
        assert!(has_label_containing(&h, "Added (5)"));
    }
}

#[test]
fn merge_status_is_not_checked_without_git() {
    let fx = fixture();
    let (runner, calls) = canned_sets(sets_ok(SETS_JSON));
    let mut h = harness_with_sets(&fx.root, runner);
    assert_eq!(
        h.state().sets_status(),
        &SetsStatus::Unavailable(Unavailable::NoGit)
    );
    h.get_by_label("Changes (5)").click();
    h.run();
    assert!(has_label_containing(
        &h,
        "Merge status unavailable: the workspace is not in a git repository"
    ));
    assert!(has_label_containing(&h, "Added (5)"));
    h.key_press_modifiers(Modifiers::COMMAND, Key::R);
    h.run();
    assert_eq!(calls.load(Ordering::SeqCst), 0, "never run without git");
}

fn pointer_click(h: &mut Harness<'_, ScriptureApp>, pos: egui::Pos2, times: usize) {
    let mut events = vec![egui::Event::PointerMoved(pos)];
    for _ in 0..times {
        for pressed in [true, false] {
            events.push(egui::Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
    }
    // One frame, so the clicks count as a double click.
    h.input_mut().events.extend(events);
    h.step();
    h.run();
}

#[test]
fn graph_click_selects_and_double_click_opens_docs() {
    let fx = fixture();
    let mut h = harness(&fx.root);
    first(&h, Role::Button, "Graph").click();
    wait_until(&mut h, "the layout to settle", |a| !a.graph_animating());
    let invoice = h
        .state()
        .graph_node_rect("billing/invoice")
        .expect("invoice is drawn");
    pointer_click(&mut h, invoice.center(), 1);
    assert_eq!(
        h.state().graph_selection().map(|i| i.as_str()),
        Some("billing/invoice")
    );
    assert_eq!(h.state().state().mode, Mode::Graph, "a click only selects");
    // Focus mode keeps the selection's neighbourhood (Invoice extends Entity).
    first(&h, Role::Button, "Focus").click();
    h.run();
    assert!(h.state().graph_node_rect("core/entity").is_some());
    assert!(h.state().graph_node_rect("billing/invoice").is_some());
    let invoice = h.state().graph_node_rect("billing/invoice").unwrap();
    pointer_click(&mut h, invoice.center(), 2);
    assert_eq!(h.state().state().mode, Mode::Docs);
    assert_eq!(current(&h).0, "billing/invoice");
}

fn snapshot_options() -> SnapshotOptions {
    SnapshotOptions::new()
        .output_path(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .threshold(1.0)
        .max_failed_pixels(40)
}

#[test]
fn snapshots_docs_and_graph() {
    let fx = fixture_with(false);
    let mut results = egui_kittest::SnapshotResults::new();
    for (theme, name) in [
        (egui::Theme::Light, "docs_light"),
        (egui::Theme::Dark, "docs_dark"),
    ] {
        let mut h = harness_with(&fx.root, theme, None);
        h.set_size(egui::vec2(1100.0, 860.0));
        h.state_mut().navigate("billing/invoice", None);
        h.run();
        results.add(h.try_snapshot_options(name, &snapshot_options()));
        results.extend_harness(&mut h);
    }
    let mut h = harness_with(&fx.root, egui::Theme::Light, None);
    h.get_by_label("Graph").click();
    wait_until(&mut h, "the layout to settle", |a| !a.graph_animating());
    h.remove_cursor();
    h.run();
    results.add(h.try_snapshot_options("graph_light", &snapshot_options()));
    results.extend_harness(&mut h);
    // The baselines were rendered on macOS (Metal). Other platforms/GPUs rasterise
    // slightly differently, so there a mismatch is reported (with `.new.png` files
    // written next to the baselines) but does not fail, unless
    // SCRIPTURE_STRICT_SNAPSHOTS is set.
    if cfg!(target_os = "macos") || std::env::var_os("SCRIPTURE_STRICT_SNAPSHOTS").is_some() {
        results.unwrap();
    } else {
        for e in results.into_inner() {
            eprintln!("snapshot differs (not failing on this platform): {e}");
        }
    }
}

#[test]
#[ignore]
fn dump_accesskit_tree() {
    let fx = fixture();
    let h = harness(&fx.root);
    let labels: Vec<String> = h
        .query_all(egui_kittest::kittest::By::new().predicate(|_| true))
        .map(|n| {
            format!(
                "{:?} {:?}",
                n.accesskit_node().role(),
                n.accesskit_node().label()
            )
        })
        .collect();
    for l in labels {
        println!("{l}");
    }
}

/// Renders this repository's own workspace for manual review:
/// `SCRIPTURE_RENDER_DIR=/tmp/out cargo test -p scripture-desktop --test ui render_repo -- --ignored`
#[test]
#[ignore]
fn render_repo_workspace() {
    let Some(out) = std::env::var_os("SCRIPTURE_RENDER_DIR").map(PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&out).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripture");
    for (theme, suffix) in [(egui::Theme::Light, "light"), (egui::Theme::Dark, "dark")] {
        let mut h = harness_with(&root, theme, None);
        h.set_size(egui::vec2(1280.0, 900.0));
        for (id, name) in [
            ("root", "root"),
            ("desktop/ux", "ux"),
            ("core/graph", "graph-entity"),
            ("cli/commands/check", "check"),
        ] {
            h.state_mut().navigate(id, None);
            h.run_ok();
            h.render()
                .unwrap()
                .save(out.join(format!("{name}-{suffix}.png")))
                .unwrap();
        }
        // The top-bar tab comes first in tree order.
        h.get_all_by_label("Graph").next().unwrap().click();
        wait_until(&mut h, "layout", |a| !a.graph_animating());
        h.render()
            .unwrap()
            .save(out.join(format!("graph-{suffix}.png")))
            .unwrap();
        h.get_all_by_label_contains("Changes (")
            .next()
            .unwrap()
            .click();
        h.run_ok();
        h.render()
            .unwrap()
            .save(out.join(format!("changes-{suffix}.png")))
            .unwrap();
        h.get_all_by_label_contains(" error")
            .next()
            .unwrap()
            .click();
        h.run_ok();
        h.render()
            .unwrap()
            .save(out.join(format!("diagnostics-{suffix}.png")))
            .unwrap();
    }
}
