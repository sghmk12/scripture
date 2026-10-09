//! Performance guards (run with `cargo test --release -- --ignored perf_`).

use std::time::{Duration, Instant};

use scripture_core::workspace::Workspace;
use scripture_core::{Graph, Lockfile};

fn generate(n: usize) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("scripture");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("scripture.toml"), "version = 1\n").unwrap();
    std::fs::write(
        root.join("README.md"),
        "---\nkind: system\n---\n# Root\n\n## Purpose\nx\n",
    )
    .unwrap();
    for g in 0..(n / 50) {
        let gd = root.join(format!("g{g}"));
        std::fs::create_dir_all(&gd).unwrap();
        std::fs::write(
            gd.join("README.md"),
            format!("---\nkind: module\n---\n# Group {g}\n"),
        )
        .unwrap();
        for i in 0..50 {
            let next = (i + 1) % 50;
            let body = format!(
                "---\nkind: class\nuses: [e{next}]\ncode: [src/g{g}/e{i}.rs]\n---\n# Entity {g}.{i}\n\nSee [next](./e{next}.md).\n\n## Responsibilities\n\n{}\n",
                "Lorem ipsum dolor sit amet. ".repeat(100)
            );
            std::fs::write(gd.join(format!("e{i}.md")), body).unwrap();
        }
    }
    dir
}

#[test]
#[ignore]
fn perf_load_1k() {
    let dir = generate(1000);
    let start = Instant::now();
    let ws = Workspace::load(&dir.path().join("scripture")).unwrap();
    let graph = Graph::build(&ws);
    let diags = scripture_core::validate::validate(&ws, &graph, &Default::default());
    let elapsed = start.elapsed();
    assert!(ws.entities().len() > 1000);
    assert!(
        diags
            .iter()
            .all(|d| d.severity != scripture_core::Severity::Error),
        "{diags:?}"
    );
    eprintln!(
        "load+graph+validate of {} entities: {elapsed:?}",
        ws.entities().len()
    );
    assert!(
        elapsed < Duration::from_millis(300),
        "budget 100 ms × 3: {elapsed:?}"
    );
}

#[test]
#[ignore]
fn perf_status_1k() {
    let dir = generate(1000);
    let ws = Workspace::load(&dir.path().join("scripture")).unwrap();
    let start = Instant::now();
    let report = scripture_core::status::pending(
        &ws,
        &Lockfile::default(),
        &scripture_core::status::NoBlobs,
    );
    let elapsed = start.elapsed();
    eprintln!("status of {} entities: {elapsed:?}", report.changes.len());
    assert!(
        elapsed < Duration::from_millis(60),
        "budget 20 ms × 3: {elapsed:?}"
    );
}
