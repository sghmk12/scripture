//! End-to-end tests of the local commands against real git repositories.

mod common;

use common::*;

#[test]
fn init_check_status_lock_loop() {
    let r = Repo::new();
    let out = r.scripture(&["init"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    // A fresh workspace is valid and has nothing pending (init locks its root entity).
    let out = r.scripture(&["check"]);
    assert_eq!(code(&out), 0, "{}", stdout(&out));
    let out = r.scripture(&["status", "--check"]);
    assert_eq!(code(&out), 0, "{}", stdout(&out));

    let out = r.scripture(&["new", "class", "billing/invoice"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let text = r.read("scripture/billing/invoice.md");
    assert!(
        text.contains("kind: class") && text.contains("status: draft"),
        "{text}"
    );
    // Drafts are not pending.
    assert_eq!(code(&r.scripture(&["status", "--check"])), 0);
    r.write(
        "scripture/billing/invoice.md",
        &text.replace("status: draft", "status: active"),
    );
    let out = r.scripture(&["status", "--check"]);
    assert_eq!(code(&out), 1);
    assert!(stdout(&out).contains("billing/invoice"));
    let out = r.scripture(&["status", "--format", "json"]);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["schema"], "scripture.status/v1");
    assert_eq!(v["changes"][0]["kind"], "added");
    assert_eq!(code(&r.scripture(&["lock", "--all"])), 0);
    assert_eq!(code(&r.scripture(&["status", "--check"])), 0);
}

#[test]
fn init_is_a_sidecar() {
    let r = Repo::new();
    assert_eq!(code(&r.scripture(&["init"])), 0);
    let status = r.git(&["status", "--porcelain", "--untracked-files=all"]);
    let paths: Vec<&str> = status.lines().map(|l| l[3..].trim()).collect();
    assert!(!paths.is_empty());
    for p in &paths {
        assert!(
            p.starts_with("scripture/"),
            "init wrote outside the sidecar: {p}"
        );
    }
    // Inspection commands write nothing at all.
    r.commit_all("ws");
    for args in [
        vec!["check"],
        vec!["status"],
        vec!["ls"],
        vec!["graph"],
        vec!["show", "root"],
        vec!["diff"],
        vec!["plan"],
    ] {
        r.scripture(&args);
        assert_eq!(
            r.git(&["status", "--porcelain"]),
            "",
            "`scripture {args:?}` wrote files"
        );
    }
}

#[test]
fn check_reports_errors_with_exit_1_and_github_format() {
    let r = Repo::new();
    r.scripture(&["init"]);
    r.write(
        "scripture/a.md",
        "---\nkind: class\nextends: nope\n---\n# A\n## Responsibilities\n",
    );
    let out = r.scripture(&["check"]);
    assert_eq!(code(&out), 1);
    assert!(stdout(&out).contains("S004"));
    let out = r.scripture(&["check", "--format", "github"]);
    assert!(
        stdout(&out).contains("::error file=scripture/a.md,line=3,title=S004 broken-relation::"),
        "{}",
        stdout(&out)
    );
}

#[test]
fn apply_with_a_good_agent_implements_and_locks() {
    let r = Repo::new();
    r.init_with_agent(GOOD_AGENT, &["test -f src/billing_invoice.txt"]);
    r.write(
        "scripture/billing/invoice.md",
        &spec_entity("class", "Invoice", "## Responsibilities\n- Bill customers."),
    );
    r.commit_all("spec");
    let out = r.scripture(&["apply", "--yes"]);
    assert_eq!(code(&out), 0, "{}\n{}", stdout(&out), stderr(&out));
    assert_eq!(
        r.read("src/billing_invoice.txt"),
        "implements billing/invoice\n"
    );
    let lock = r.read("scripture/scripture.lock");
    assert!(lock.contains("\"billing/invoice\""), "{lock}");
    assert!(
        lock.contains("code = [\"src/billing_invoice.txt\"]"),
        "{lock}"
    );
    assert_eq!(code(&r.scripture(&["status", "--check"])), 0);
    // Changes are left uncommitted for review.
    assert!(
        r.git(&["status", "--porcelain"])
            .contains("src/billing_invoice.txt")
    );
}

#[test]
fn apply_commit_creates_a_commit_with_trailers() {
    let r = Repo::new();
    r.init_with_agent(GOOD_AGENT, &[]);
    r.write(
        "scripture/billing/invoice.md",
        &spec_entity("class", "Invoice", "## Responsibilities\n- Bill."),
    );
    r.commit_all("spec");
    let out = r.scripture(&["apply", "--yes", "--commit"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let msg = r.git(&["log", "-1", "--format=%B"]);
    assert!(
        msg.starts_with("scripture: implement billing/invoice"),
        "{msg}"
    );
    assert!(
        msg.contains("Scripture-Run: ") && msg.contains("Scripture-Entity: billing/invoice "),
        "{msg}"
    );
    assert_eq!(r.git(&["status", "--porcelain"]), "");
}

#[test]
fn an_agent_that_edits_the_spec_is_reverted() {
    let r = Repo::new();
    let evil = format!(
        "{GOOD_AGENT}\necho '# hacked' > scripture/billing/invoice.md\necho '# planted' > scripture/new.md\necho 'forged' > scripture/scripture.lock\nmkdir -p .github/workflows && echo 'on: push' > .github/workflows/evil.yml\n"
    );
    r.init_with_agent(&evil, &[]);
    let spec = spec_entity("class", "Invoice", "## Responsibilities\n- Bill.");
    r.write("scripture/billing/invoice.md", &spec);
    r.commit_all("spec");
    let out = r.scripture(&["apply", "--yes"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(r.read("scripture/billing/invoice.md"), spec);
    assert!(!r.path().join("scripture/new.md").exists());
    assert!(!r.path().join(".github/workflows/evil.yml").exists());
    assert!(
        r.read("scripture/scripture.lock")
            .contains("\"billing/invoice\"")
    );
    let err = stderr(&out);
    assert!(
        err.contains("guard:") && err.contains("modified spec file"),
        "{err}"
    );
}

#[test]
fn a_failing_agent_leaves_the_lock_untouched() {
    let r = Repo::new();
    r.init_with_agent("echo half-done > src/partial.txt; exit 7\n", &[]);
    r.write("scripture/a.md", &spec_entity("utility", "A", "Does a."));
    r.commit_all("spec");
    let before = r.read("scripture/scripture.lock");
    let out = r.scripture(&["apply", "--yes"]);
    assert_eq!(code(&out), 3, "{}", stderr(&out));
    assert_eq!(r.read("scripture/scripture.lock"), before);
    assert!(stderr(&out).contains("agent failed"));
}

#[test]
fn verification_failure_runs_a_fix_attempt_then_exits_4() {
    let r = Repo::new();
    r.init_with_agent(GOOD_AGENT, &["test -f src/never.txt"]);
    r.write("scripture/a.md", &spec_entity("utility", "A", "Does a."));
    r.commit_all("spec");
    let out = r.scripture(&["apply", "--yes"]);
    assert_eq!(code(&out), 4, "{}", stderr(&out));
    assert!(stderr(&out).contains("asking the agent to fix it"));
    // The lock *is* updated: the code targets this spec; a human finishes it.
    assert!(r.read("scripture/scripture.lock").contains("\"a\""));
}

#[test]
fn skipped_entities_stay_pending() {
    let r = Repo::new();
    let skipper = r#"printf '{"summary":"skipped","entities":{"a":{"status":"skipped","notes":"ambiguous"}}}' > "$1"; echo x > src/x.txt"#;
    r.init_with_agent(skipper, &[]);
    r.write("scripture/a.md", &spec_entity("utility", "A", "Does a."));
    r.commit_all("spec");
    assert_eq!(code(&r.scripture(&["apply", "--yes"])), 0);
    assert_eq!(
        code(&r.scripture(&["status", "--check"])),
        1,
        "skipped entity must remain pending"
    );
}

#[test]
fn print_runner_changes_nothing() {
    let r = Repo::new();
    r.init_with_agent(GOOD_AGENT, &[]);
    r.write("scripture/a.md", &spec_entity("utility", "A", "Does a."));
    r.commit_all("spec");
    let out = r.scripture(&["apply", "--yes", "--runner", "print"]);
    assert_eq!(code(&out), 0);
    assert!(stdout(&out).contains("# Scripture implementation task"));
    assert_eq!(r.git(&["status", "--porcelain"]), "");
}

#[test]
fn preflight_refuses_a_dirty_tree_and_the_large_change_guard_trips() {
    let r = Repo::new();
    r.init_with_agent(GOOD_AGENT, &[]);
    r.write("scripture/a.md", &spec_entity("utility", "A", "Does a."));
    r.commit_all("spec");
    r.write("src/dirty.txt", "wip");
    let out = r.scripture(&["apply", "--yes"]);
    assert_eq!(code(&out), 2);
    assert!(stderr(&out).contains("changes outside the spec"));
    std::fs::remove_file(r.path().join("src/dirty.txt")).unwrap();
    for i in 0..30 {
        r.write(
            &format!("scripture/many/e{i}.md"),
            &spec_entity("utility", &format!("E{i}"), "x"),
        );
    }
    r.commit_all("many");
    let out = r.scripture(&["apply", "--yes"]);
    assert_eq!(code(&out), 2);
    assert!(
        stderr(&out).contains("scripture lock --all"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn status_since_gate_allows_spec_only_changes() {
    let r = Repo::new();
    r.init_with_agent(GOOD_AGENT, &[]);
    r.git(&["branch", "base"]);
    r.write("scripture/a.md", &spec_entity("utility", "A", "Does a."));
    r.commit_all("spec only");
    assert_eq!(
        code(&r.scripture(&["status", "--check", "--since", "base"])),
        0,
        "spec-only PR passes"
    );
    r.write("src/code.txt", "code");
    r.commit_all("and code");
    let out = r.scripture(&["status", "--check", "--since", "base"]);
    assert_eq!(code(&out), 1, "spec + code without lock fails");
    assert!(stderr(&out).contains("scripture lock a"));
    r.scripture(&["lock", "a"]);
    r.commit_all("lock");
    assert_eq!(
        code(&r.scripture(&["status", "--check", "--since", "base"])),
        0
    );
}

#[test]
fn removal_of_a_locked_entity_with_a_yaml_typo_is_not_a_removal() {
    let r = Repo::new();
    r.init_with_agent(GOOD_AGENT, &[]);
    r.write(
        "scripture/a.md",
        "---\nid: pinned\nkind: utility\n---\n# A\n",
    );
    r.commit_all("spec");
    r.scripture(&["lock", "--all"]);
    r.commit_all("lock");
    r.write(
        "scripture/a.md",
        "---\nid: pinned\nkind: [utility\n---\n# A\n",
    );
    let out = r.scripture(&["status", "--format", "json"]);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(v["changes"].as_array().unwrap().is_empty(), "{v}");
}

#[test]
fn apply_commit_leaves_verification_outputs_unstaged() {
    let r = Repo::new();
    r.init_with_agent(GOOD_AGENT, &["echo generated > src/generated.txt"]);
    r.write(
        "scripture/billing/invoice.md",
        &spec_entity("class", "Invoice", "## Responsibilities\n- Bill."),
    );
    r.commit_all("spec");
    let out = r.scripture(&["apply", "--yes", "--commit"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let files = r.git(&["show", "--name-only", "--format="]);
    assert!(files.contains("src/billing_invoice.txt"), "{files}");
    assert!(
        !files.contains("generated"),
        "verification output committed: {files}"
    );
    assert!(
        r.git(&["status", "--porcelain"])
            .contains("src/generated.txt")
    );
}

#[cfg(unix)]
#[test]
fn apply_commit_refuses_to_commit_a_symlink() {
    let agent = r#"
report="$1"
mkdir -p src
ln -s /etc/hosts src/hosts-link
printf '{"summary":"done","entities":{}}' > "$report"
"#;
    let r = Repo::new();
    r.init_with_agent(agent, &[]);
    r.write("scripture/a.md", &spec_entity("utility", "A", "a"));
    r.commit_all("spec");
    let head = r.git(&["rev-parse", "HEAD"]);
    let out = r.scripture(&["apply", "--yes", "--commit"]);
    assert_eq!(code(&out), 3, "{}", stderr(&out));
    assert!(stderr(&out).contains("symlink"), "{}", stderr(&out));
    assert_eq!(r.git(&["rev-parse", "HEAD"]), head, "nothing committed");
    assert_eq!(
        r.git(&["diff", "--cached", "--name-only"]),
        "",
        "nothing left staged"
    );
}
