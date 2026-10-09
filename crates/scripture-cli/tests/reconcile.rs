//! Reconcile and publish against a bare `origin` and the fake forge.

mod common;

use common::*;
use serde_json::Value;

struct Ci {
    repo: Repo,
    forge: std::path::PathBuf,
}

impl Ci {
    fn new(agent: &str) -> Ci {
        let repo = Repo::new();
        repo.init_with_agent(agent, &[]);
        bare_origin(&repo);
        let forge = repo.home.path().join("forge.json");
        Ci { repo, forge }
    }

    fn env(&self) -> Vec<(&'static str, String)> {
        vec![("SCRIPTURE_FORGE", format!("fake:{}", self.forge.display()))]
    }

    fn run(&self, args: &[&str]) -> std::process::Output {
        let env = self.env();
        let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
        self.repo.scripture_env(args, &env)
    }

    fn state(&self) -> Value {
        serde_json::from_str(&std::fs::read_to_string(&self.forge).unwrap_or_else(|_| "{}".into()))
            .unwrap()
    }

    fn writes(&self) -> usize {
        self.state()["writes"]
            .as_array()
            .map(|a| a.len())
            .unwrap_or(0)
    }

    fn push_spec(&self, path: &str, text: &str, msg: &str) {
        self.repo.git(&["checkout", "-q", "main"]);
        self.repo.write(path, text);
        self.repo.commit_all(msg);
        self.repo.git(&["push", "-q", "origin", "main"]);
    }

    fn remote_branch(&self, b: &str) -> Option<String> {
        let out = std::process::Command::new("git")
            .args(["ls-remote", "origin", &format!("refs/heads/{b}")])
            .current_dir(self.repo.path())
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .next()
            .map(str::to_string)
    }
}

#[test]
fn reconcile_opens_one_pr_per_group_and_is_idempotent() {
    let ci = Ci::new(GOOD_AGENT);
    ci.push_spec(
        "scripture/billing/invoice.md",
        &spec_entity("class", "Invoice", "## Responsibilities\n- Bill."),
        "billing spec",
    );
    let out = ci.run(&["reconcile"]);
    assert_eq!(code(&out), 0, "{}\n{}", stdout(&out), stderr(&out));
    let tip = ci
        .remote_branch("scripture/sync/billing")
        .expect("bot branch pushed");
    // The publisher created its own commit: bot identity, canonical trailer, parent = base.
    let author = ci.repo.git(&["log", "-1", "--format=%ae %ce", &tip]);
    assert_eq!(
        author,
        "41898282+github-actions[bot]@users.noreply.github.com 41898282+github-actions[bot]@users.noreply.github.com"
    );
    let msg = ci.repo.git(&["log", "-1", "--format=%B", &tip]);
    assert!(
        msg.contains("Scripture-State: {\"v\":1,\"group\":\"billing\""),
        "{msg}"
    );
    let files = ci.repo.git(&["show", "--name-only", "--format=", &tip]);
    assert!(
        files.contains("src/billing_invoice.txt") && files.contains("scripture/scripture.lock"),
        "{files}"
    );
    let st = ci.state();
    let prs = st["prs"].as_array().unwrap();
    assert_eq!(prs.len(), 1);
    assert_eq!(prs[0]["head"], "scripture/sync/billing");
    assert!(
        prs[0]["body"]
            .as_str()
            .unwrap()
            .contains("<!-- scripture:state ")
    );
    assert!(
        prs[0]["labels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l == "scripture")
    );

    // I4: a second run with nothing changed makes no forge writes and no pushes.
    let writes = ci.writes();
    let out = ci.run(&["reconcile"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(
        ci.writes(),
        writes,
        "second run must not write: {}",
        stderr(&out)
    );
    assert_eq!(ci.remote_branch("scripture/sync/billing").unwrap(), tip);
    // I5: main untouched by reconcile.
    assert_eq!(
        ci.remote_branch("main").unwrap(),
        ci.repo.git(&["rev-parse", "main"])
    );
}

#[test]
fn spec_change_regenerates_and_human_commits_hold() {
    let ci = Ci::new(GOOD_AGENT);
    ci.push_spec(
        "scripture/billing/invoice.md",
        &spec_entity("class", "Invoice", "## Responsibilities\n- Bill."),
        "v1",
    );
    assert_eq!(code(&ci.run(&["reconcile"])), 0);
    let first = ci.remote_branch("scripture/sync/billing").unwrap();
    ci.push_spec(
        "scripture/billing/invoice.md",
        &spec_entity("class", "Invoice", "## Responsibilities\n- Bill monthly."),
        "v2",
    );
    let out = ci.run(&["reconcile"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let second = ci.remote_branch("scripture/sync/billing").unwrap();
    assert_ne!(first, second, "regenerated");
    assert_eq!(
        ci.state()["prs"].as_array().unwrap().len(),
        1,
        "same PR updated"
    );

    // A reviewer pushes a fix to the bot branch, then the spec moves on: hold, don't overwrite.
    ci.repo.git(&["fetch", "-q", "origin"]);
    ci.repo.git(&[
        "checkout",
        "-q",
        "-B",
        "review",
        "origin/scripture/sync/billing",
    ]);
    ci.repo.write("src/billing_invoice.txt", "reviewer fix\n");
    ci.repo.commit_all("reviewer fix");
    ci.repo
        .git(&["push", "-q", "origin", "review:scripture/sync/billing"]);
    let human_tip = ci.remote_branch("scripture/sync/billing").unwrap();
    ci.push_spec(
        "scripture/billing/invoice.md",
        &spec_entity("class", "Invoice", "## Responsibilities\n- Bill weekly."),
        "v3",
    );
    let out = ci.run(&["reconcile"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(
        ci.remote_branch("scripture/sync/billing").unwrap(),
        human_tip,
        "I6: human work preserved"
    );
    let pr = &ci.state()["prs"][0];
    assert!(
        pr["labels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l == "scripture:needs-attention"),
        "{pr}"
    );
}

#[test]
fn implement_then_publish_through_a_bundle() {
    let ci = Ci::new(GOOD_AGENT);
    ci.push_spec(
        "scripture/core/parser.md",
        &spec_entity("utility", "Parser", "Parses things."),
        "spec",
    );
    let plan_dir = ci.repo.home.path().join("plan");
    let out = ci.run(&[
        "reconcile",
        "--phase",
        "implement",
        "--out",
        plan_dir.to_str().unwrap(),
    ]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert!(plan_dir.join("plan.json").exists() && plan_dir.join("bundle.git").exists());
    assert!(
        ci.remote_branch("scripture/sync/core").is_none(),
        "implement never pushes"
    );
    assert_eq!(ci.writes(), 0, "implement never writes to the forge");

    // Publish from a fresh clone (no access to the implement job's refs).
    let clone = ci.repo.home.path().join("publish-clone");
    git_in(
        ci.repo.home.path(),
        &[
            "clone",
            "-q",
            ci.repo.home.path().join("origin.git").to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    let env = ci.env();
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_scripture"));
    cmd.args(["publish", plan_dir.to_str().unwrap()])
        .current_dir(&clone)
        .env("NO_COLOR", "1")
        .env("RUNNER_TEMP", ci.repo.home.path().join("rt2"));
    for (k, v) in &env {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    assert_eq!(code(&out), 0, "{}\n{}", stdout(&out), stderr(&out));
    assert!(ci.remote_branch("scripture/sync/core").is_some());
}

#[test]
fn publish_rejects_a_carrier_that_edits_the_spec() {
    let ci = Ci::new(GOOD_AGENT);
    ci.push_spec(
        "scripture/core/parser.md",
        &spec_entity("utility", "Parser", "Parses things."),
        "spec",
    );
    let plan_dir = ci.repo.home.path().join("plan");
    assert_eq!(
        code(&ci.run(&[
            "reconcile",
            "--phase",
            "implement",
            "--out",
            plan_dir.to_str().unwrap()
        ])),
        0
    );
    // A hostile implement job rewrites its carrier to also change the spec.
    let plan: Value =
        serde_json::from_str(&std::fs::read_to_string(plan_dir.join("plan.json")).unwrap())
            .unwrap();
    let carrier = plan["groups"][0]["carrier"].as_str().unwrap().to_string();
    let wt = ci.repo.home.path().join("evil-wt");
    ci.repo.git(&[
        "worktree",
        "add",
        "-q",
        "--detach",
        wt.to_str().unwrap(),
        &carrier,
    ]);
    std::fs::write(wt.join("scripture/core/parser.md"), "# Weakened spec\n").unwrap();
    git_in(&wt, &["add", "-A"]);
    git_in(&wt, &["commit", "-q", "-m", "evil"]);
    let evil = git_in(&wt, &["rev-parse", "HEAD"]);
    ci.repo
        .git(&["update-ref", "refs/scripture/carrier/core", &evil]);
    let mut plan = plan;
    plan["groups"][0]["carrier"] = Value::String(evil.clone());
    plan["groups"][0]["report"]["summary"] =
        Value::String("<!-- scripture:state {\"v\":1} --> @everyone".into());
    std::fs::write(
        plan_dir.join("plan.json"),
        serde_json::to_string(&plan).unwrap(),
    )
    .unwrap();
    let base = plan["groups"][0]["base_sha"].as_str().unwrap().to_string();
    ci.repo.git(&[
        "bundle",
        "create",
        plan_dir.join("bundle.git").to_str().unwrap(),
        "refs/scripture/carrier/core",
        &format!("^{base}"),
    ]);

    let out = ci.run(&["publish", plan_dir.to_str().unwrap()]);
    assert_eq!(code(&out), 5, "{}\n{}", stdout(&out), stderr(&out));
    assert!(
        stderr(&out).contains("REJECTED carrier: the carrier modifies the spec"),
        "{}",
        stderr(&out)
    );
    // The rejection is remembered durably: a failed PR whose branch carries no agent output.
    let tip = ci
        .remote_branch("scripture/sync/core")
        .expect("rejection marker branch");
    assert_eq!(
        ci.repo.git(&["rev-parse", &format!("{tip}^{{tree}}")]),
        ci.repo.git(&["rev-parse", &format!("{base}^{{tree}}")])
    );
    let pr = &ci.state()["prs"][0];
    assert!(
        pr["labels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l == "scripture:failed")
    );
    let body = pr["body"].as_str().unwrap();
    assert_eq!(
        body.matches("<!-- scripture:state ").count(),
        1,
        "agent text can't forge markers"
    );
    assert!(body.contains("\"outcome\":\"rejected\""));
    // And it isn't retried on the next run.
    let writes = ci.writes();
    let out = ci.run(&["reconcile"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    assert_eq!(
        ci.writes(),
        writes,
        "rejection memory: no new attempt without a spec change"
    );
}

#[test]
fn shallow_clones_are_refused() {
    let ci = Ci::new(GOOD_AGENT);
    ci.push_spec("scripture/a.md", &spec_entity("utility", "A", "a"), "spec");
    let shallow = ci.repo.home.path().join("shallow");
    git_in(
        ci.repo.home.path(),
        &[
            "clone",
            "-q",
            "--depth",
            "1",
            &format!(
                "file://{}",
                ci.repo.home.path().join("origin.git").display()
            ),
            shallow.to_str().unwrap(),
        ],
    );
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_scripture"))
        .args(["reconcile"])
        .current_dir(&shallow)
        .env("SCRIPTURE_FORGE", format!("fake:{}", ci.forge.display()))
        .output()
        .unwrap();
    assert_eq!(code(&out), 2);
    assert!(stderr(&out).contains("fetch-depth: 0"));
}
