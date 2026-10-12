//! The deterministic per-change-set decision (sync model §8.3). Both reconcile phases
//! run it on observations they gathered themselves.
//!
//! Scripture doesn't care who reviews or merges an implementation PR (people or
//! agents). It keeps each change set's PR current: new spec changes that join an open
//! set are **stacked** onto its branch, on top of whatever anyone else committed there.

use std::collections::{BTreeMap, BTreeSet};

use super::marker::Marker;
use crate::forge::PullRequest;

pub const LABEL_REGENERATE: &str = "scripture:regenerate";
pub const LABEL_ATTENTION: &str = "scripture:needs-attention";
pub const LABEL_FAILED: &str = "scripture:failed";
pub const LABEL_REMOVAL: &str = "scripture:removal";

#[derive(Debug, Clone, Default)]
pub struct Observation {
    /// The change set's key.
    pub group: String,
    /// D_s at the base: non-cosmetic actionable changes (id → digest or None).
    pub desired: BTreeMap<String, Option<String>>,
    /// Ids of this set whose changes are blocked or whose entries are load-frozen.
    pub blocked: BTreeSet<String>,
    pub branch_tip: Option<String>,
    /// `B..tip` is non-empty.
    pub ahead: bool,
    /// `B..tip` contains a commit Scripture didn't author (a person's or another
    /// agent's; clean merges are mechanical and don't count).
    pub human: bool,
    pub open_pr: Option<PullRequest>,
    /// Closed PRs for the branch, most recently closed first.
    pub closed: Vec<PullRequest>,
    /// The tip's trailer marker if the tip is a bot commit, else the PR body marker.
    pub marker: Option<Marker>,
    /// `merge-check(B, tip)` reports conflicts outside the lock.
    pub conflicts: bool,
    /// `merge-check(B, tip)` reports conflicts, all of them in `scripture.lock`.
    pub lock_conflict: bool,
    /// The set is in `--retry`.
    pub retry: bool,
    /// Why new changes can't be stacked onto the open PR's branch, if they can't.
    pub unstackable: Option<String>,
    /// An update combined this open set into another one (key, PR number).
    pub absorbed_into: Option<(String, u64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    SpecChanged,
    Forced,
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Nothing(String),
    Hold(String),
    Refresh,
    Close,
    DeleteBranch,
    OpenPr,
    /// Merge the base into the PR's branch, resolving lock-only conflicts; no agent.
    MergeBase,
    /// Implement only what changed since the PR's branch, on top of it (fast-forward).
    Stack,
    /// Close this PR: its changes now belong to the set of PR `pr`.
    Absorbed {
        into: String,
        pr: u64,
    },
    /// Implement the whole set from the base (a new branch, or rebuilding one).
    Regenerate {
        cause: Cause,
        archive: bool,
    },
}

impl Decision {
    pub fn label(&self) -> String {
        match self {
            Decision::Nothing(r) => format!("nothing ({r})"),
            Decision::Hold(r) => format!("hold ({r})"),
            Decision::Refresh => "up to date".into(),
            Decision::Close => "close (superseded)".into(),
            Decision::DeleteBranch => "delete leftover branch".into(),
            Decision::OpenPr => "open PR for existing branch".into(),
            Decision::MergeBase => "merge the base (resolve lock conflicts)".into(),
            Decision::Stack => "stack new changes onto the open PR".into(),
            Decision::Absorbed { pr, .. } => format!("combine into #{pr}"),
            Decision::Regenerate { cause, archive } => format!(
                "regenerate ({}{})",
                match cause {
                    Cause::SpecChanged => "spec changed",
                    Cause::Forced => "forced",
                    Cause::Conflict => "conflicts with base",
                },
                if *archive {
                    ", archiving others' commits"
                } else {
                    ""
                }
            ),
        }
    }

    pub fn needs_agent(&self) -> bool {
        matches!(self, Decision::Regenerate { .. } | Decision::Stack)
    }
}

pub fn decide(o: &Observation, max_regenerations: u32) -> Decision {
    let pr = o.open_pr.as_ref();
    let rebuild = pr.is_some_and(|p| p.labels.iter().any(|l| l == LABEL_REGENERATE));
    let m = o.marker.as_ref();
    // A branch whose tip was merged (squash, rebase or merge commit) is consumed: its
    // content reached the base, so its commits are no longer work to protect.
    let consumed = pr.is_none()
        && o.branch_tip
            .as_deref()
            .is_some_and(|t| o.closed.iter().any(|p| p.merged && p.head_sha == t));
    // Commits someone else pushed to the branch, which Scripture never discards.
    let foreign = o.human && !consumed;
    let ahead = o.ahead && !consumed;

    if pr.is_some()
        && let Some((into, number)) = &o.absorbed_into
    {
        return Decision::Absorbed {
            into: into.clone(),
            pr: *number,
        };
    }
    if let Some(m) = m
        && m.desired.keys().any(|id| o.blocked.contains(id))
        && pr.is_some()
    {
        return Decision::Hold("the PR covers entities that now have errors".into());
    }
    if o.desired.is_empty() {
        return match (pr, foreign, o.branch_tip.is_some()) {
            (Some(_), false, _) => Decision::Close,
            (Some(_), true, _) => {
                Decision::Hold("nothing pending, but the branch has others' commits".into())
            }
            (None, false, true) => Decision::DeleteBranch,
            // Others' unmerged commits without a PR are left alone until there is work.
            _ => Decision::Nothing("nothing pending".into()),
        };
    }
    if pr.is_some() {
        if rebuild {
            return Decision::Regenerate {
                cause: Cause::Forced,
                archive: foreign,
            };
        }
        let current = m.is_some_and(|m| m.desired == o.desired);
        if current && !o.retry {
            if o.lock_conflict && o.unstackable.is_none() {
                return Decision::MergeBase;
            }
            if !foreign && o.conflicts {
                return if m.is_some_and(|m| m.regenerations < max_regenerations) {
                    Decision::Regenerate {
                        cause: Cause::Conflict,
                        archive: false,
                    }
                } else {
                    Decision::Hold(
                        "conflicts with the base branch; regeneration limit reached".into(),
                    )
                };
            }
            return Decision::Refresh;
        }
        // New changes joined the set (or a retry): stack them onto the branch.
        return match &o.unstackable {
            None => Decision::Stack,
            // Nobody else's work is on the branch: rebuilding it loses nothing.
            Some(_) if !foreign => Decision::Regenerate {
                cause: Cause::SpecChanged,
                archive: false,
            },
            // Held where the PR can carry the label and the explanation (sync model I9).
            Some(why) => Decision::Hold(format!("can't stack new changes: {why}")),
        };
    }
    if !o.retry {
        if let Some(last) = o.closed.iter().find(|p| {
            !p.merged
                && super::marker::from_body(&p.body)
                    .is_some_and(|m| m.group == o.group && m.closed_by.is_none())
        }) && super::marker::from_body(&last.body).is_some_and(|lm| lm.desired == o.desired)
        {
            return Decision::Nothing(
                "a reviewer closed the PR for exactly this spec state".into(),
            );
        }
        if o.branch_tip.is_some() && !foreign && ahead && m.is_some_and(|m| m.desired == o.desired)
        {
            return Decision::OpenPr;
        }
    }
    Decision::Regenerate {
        cause: if o.retry {
            Cause::Forced
        } else {
            Cause::SpecChanged
        },
        // Others' unmerged commits are archived before the branch is rewritten (I6).
        archive: foreign,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(n: char) -> Option<String> {
        Some(n.to_string().repeat(40))
    }

    fn marker(
        desired: &BTreeMap<String, Option<String>>,
        regens: u32,
        closed_by: Option<&str>,
    ) -> Marker {
        Marker {
            v: 1,
            group: "g".into(),
            desired: desired.clone(),
            outcome: "implemented".into(),
            regenerations: regens,
            attempted_at: "2026-10-08T00:00:00Z".into(),
            closed_by: closed_by.map(str::to_string),
        }
    }

    fn pr(labels: &[&str], body: String, open: bool, merged: bool) -> PullRequest {
        PullRequest {
            number: 1,
            url: String::new(),
            head: "scripture/sync/g".into(),
            head_sha: "t".into(),
            base: "main".into(),
            title: String::new(),
            body,
            open,
            merged,
            closed_at: Some("2026-10-01T00:00:00Z".into()),
            labels: labels.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn desired(c: char) -> BTreeMap<String, Option<String>> {
        [("g/a".to_string(), d(c))].into()
    }

    fn base() -> Observation {
        Observation {
            group: "g".into(),
            desired: desired('a'),
            ..Default::default()
        }
    }

    #[test]
    fn new_work_regenerates() {
        assert_eq!(
            decide(&base(), 2),
            Decision::Regenerate {
                cause: Cause::SpecChanged,
                archive: false
            }
        );
    }

    #[test]
    fn up_to_date_pr_is_refreshed_only() {
        let o = Observation {
            open_pr: Some(pr(&[], String::new(), true, false)),
            marker: Some(marker(&desired('a'), 0, None)),
            branch_tip: Some("t".into()),
            ahead: true,
            ..base()
        };
        assert_eq!(decide(&o, 2), Decision::Refresh);
    }

    #[test]
    fn new_changes_stack_onto_the_open_pr_whoever_committed() {
        let mut o = Observation {
            open_pr: Some(pr(&[], String::new(), true, false)),
            marker: Some(marker(&desired('b'), 0, None)),
            branch_tip: Some("t".into()),
            ahead: true,
            ..base()
        };
        assert_eq!(decide(&o, 2), Decision::Stack);
        // Reviewers' commits (people or agents) are kept and stacked on.
        o.human = true;
        assert_eq!(decide(&o, 2), Decision::Stack);
        // Can't stack (the branch edits the spec): hold, because others' work is there.
        o.unstackable = Some("the branch changes spec or protected files (x)".into());
        assert!(matches!(decide(&o, 2), Decision::Hold(_)));
        // ... but a bot-only branch is simply rebuilt.
        o.human = false;
        assert_eq!(
            decide(&o, 2),
            Decision::Regenerate {
                cause: Cause::SpecChanged,
                archive: false
            }
        );
        // The hand-back label rebuilds from the base, archiving others' commits.
        o.human = true;
        o.open_pr = Some(pr(&[LABEL_REGENERATE], String::new(), true, false));
        assert_eq!(
            decide(&o, 2),
            Decision::Regenerate {
                cause: Cause::Forced,
                archive: true
            }
        );
    }

    #[test]
    fn a_set_combined_into_another_closes_its_pr() {
        let o = Observation {
            open_pr: Some(pr(&[], String::new(), true, false)),
            marker: Some(marker(&desired('a'), 0, None)),
            branch_tip: Some("t".into()),
            absorbed_into: Some(("older".into(), 7)),
            desired: BTreeMap::new(),
            ..base()
        };
        assert_eq!(
            decide(&o, 2),
            Decision::Absorbed {
                into: "older".into(),
                pr: 7
            }
        );
    }

    #[test]
    fn conflicts_regenerate_until_the_limit() {
        let mut o = Observation {
            open_pr: Some(pr(&[], String::new(), true, false)),
            marker: Some(marker(&desired('a'), 1, None)),
            branch_tip: Some("t".into()),
            ahead: true,
            conflicts: true,
            ..base()
        };
        assert_eq!(
            decide(&o, 2),
            Decision::Regenerate {
                cause: Cause::Conflict,
                archive: false
            }
        );
        o.marker = Some(marker(&desired('a'), 2, None));
        assert!(matches!(decide(&o, 2), Decision::Hold(_)));
    }

    #[test]
    fn retry_restacks_an_up_to_date_pr() {
        let o = Observation {
            open_pr: Some(pr(&[], String::new(), true, false)),
            marker: Some(marker(&desired('a'), 0, None)),
            retry: true,
            ..base()
        };
        assert_eq!(decide(&o, 2), Decision::Stack);
    }

    #[test]
    fn blocked_ids_hold() {
        let o = Observation {
            open_pr: Some(pr(&[], String::new(), true, false)),
            marker: Some(marker(&desired('a'), 0, None)),
            blocked: ["g/a".to_string()].into(),
            desired: BTreeMap::new(),
            ..base()
        };
        assert!(
            matches!(decide(&o, 2), Decision::Hold(_)),
            "must not close as superseded"
        );
    }

    #[test]
    fn nothing_pending_closes_or_cleans_up() {
        let mut o = Observation {
            desired: BTreeMap::new(),
            open_pr: Some(pr(&[], String::new(), true, false)),
            ..base()
        };
        assert_eq!(decide(&o, 2), Decision::Close);
        o.human = true;
        assert!(matches!(decide(&o, 2), Decision::Hold(_)));
        let o = Observation {
            desired: BTreeMap::new(),
            branch_tip: Some("t".into()),
            ..base()
        };
        assert_eq!(decide(&o, 2), Decision::DeleteBranch);
        let o = Observation {
            desired: BTreeMap::new(),
            ..base()
        };
        assert!(matches!(decide(&o, 2), Decision::Nothing(_)));
    }

    #[test]
    fn rejection_memory_ignores_scripture_closes_and_respects_retry() {
        let rejected = pr(&[], marker(&desired('a'), 0, None).body(), false, false);
        let o = Observation {
            closed: vec![rejected.clone()],
            ..base()
        };
        assert!(matches!(decide(&o, 2), Decision::Nothing(_)));
        let superseded = pr(
            &[],
            marker(&desired('a'), 0, Some("scripture")).body(),
            false,
            false,
        );
        let o = Observation {
            closed: vec![superseded],
            ..base()
        };
        assert!(
            decide(&o, 2).needs_agent(),
            "Scripture's own close is not a rejection"
        );
        let o = Observation {
            closed: vec![rejected.clone()],
            desired: desired('b'),
            ..base()
        };
        assert!(
            decide(&o, 2).needs_agent(),
            "a new spec state is worth a new attempt"
        );
        let o = Observation {
            closed: vec![rejected],
            retry: true,
            ..base()
        };
        assert!(decide(&o, 2).needs_agent());
    }

    #[test]
    fn crash_recovery_opens_a_pr_without_the_agent() {
        let o = Observation {
            branch_tip: Some("t".into()),
            ahead: true,
            marker: Some(marker(&desired('a'), 0, None)),
            ..base()
        };
        assert_eq!(decide(&o, 2), Decision::OpenPr);
        // Merged-then-reverted: branch not ahead of base → regenerate instead of a 422 loop.
        let o = Observation {
            branch_tip: Some("t".into()),
            ahead: false,
            marker: Some(marker(&desired('a'), 0, None)),
            ..base()
        };
        assert!(decide(&o, 2).needs_agent());
    }

    #[test]
    fn a_merged_branch_is_consumed_even_with_human_commits() {
        // A reviewer fixed the bot branch, then squash-merged it; the branch survived.
        let merged = pr(&[], marker(&desired('a'), 0, None).body(), false, true);
        let o = Observation {
            branch_tip: Some("t".into()),
            ahead: true,
            human: true,
            closed: vec![merged.clone()],
            desired: desired('b'),
            ..base()
        };
        assert_eq!(
            decide(&o, 2),
            Decision::Regenerate {
                cause: Cause::SpecChanged,
                archive: false
            }
        );
        let o = Observation {
            desired: BTreeMap::new(),
            ..o
        };
        assert_eq!(decide(&o, 2), Decision::DeleteBranch);
        // Bot-only, merged, same desired state (e.g. entities skipped): not reopened.
        let o = Observation {
            branch_tip: Some("t".into()),
            ahead: true,
            closed: vec![merged],
            marker: Some(marker(&desired('a'), 0, None)),
            ..base()
        };
        assert!(decide(&o, 2).needs_agent(), "{:?}", decide(&o, 2));
    }

    #[test]
    fn human_work_without_a_pr_is_archived_then_regenerated() {
        let o = Observation {
            branch_tip: Some("t".into()),
            ahead: true,
            human: true,
            ..base()
        };
        assert_eq!(
            decide(&o, 2),
            Decision::Regenerate {
                cause: Cause::SpecChanged,
                archive: true
            }
        );
    }

    #[test]
    fn markers_of_other_groups_are_not_rejection_memory() {
        let mut other = marker(&desired('a'), 0, None);
        other.group = "elsewhere".into();
        let o = Observation {
            closed: vec![pr(&[], other.body(), false, false)],
            ..base()
        };
        assert!(decide(&o, 2).needs_agent());
    }

    #[test]
    fn hold_always_has_a_pr_to_carry_it() {
        let bools = [false, true];
        for open in bools {
            for human in bools {
                for ahead in bools {
                    for conflicts in bools {
                        for retry in bools {
                            for empty in bools {
                                for marker_state in 0..3 {
                                    for blocked in bools {
                                        for stackable in bools {
                                            for extra in 0..4 {
                                                let m = match marker_state {
                                                    0 => None,
                                                    1 => Some(marker(&desired('a'), 2, None)),
                                                    _ => Some(marker(&desired('z'), 0, None)),
                                                };
                                                let o = Observation {
                                                    desired: if empty {
                                                        BTreeMap::new()
                                                    } else {
                                                        desired('a')
                                                    },
                                                    blocked: if blocked {
                                                        ["g/a".to_string()].into()
                                                    } else {
                                                        BTreeSet::new()
                                                    },
                                                    branch_tip: Some("x".into()),
                                                    ahead,
                                                    human,
                                                    open_pr: open.then(|| {
                                                        let labels: &[&str] = if extra == 1 {
                                                            &[LABEL_REGENERATE]
                                                        } else {
                                                            &[]
                                                        };
                                                        pr(labels, String::new(), true, false)
                                                    }),
                                                    absorbed_into: (extra == 2)
                                                        .then(|| ("s".to_string(), 9)),
                                                    lock_conflict: extra == 3,
                                                    marker: m,
                                                    conflicts,
                                                    retry,
                                                    unstackable: (!stackable)
                                                        .then(|| "x".to_string()),
                                                    ..base()
                                                };
                                                if let Decision::Hold(why) = decide(&o, 2) {
                                                    assert!(
                                                        open,
                                                        "Hold without a PR ({why}): {o:?}"
                                                    );
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
