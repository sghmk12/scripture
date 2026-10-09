//! Property tests for the lock and pending-change invariants.

use proptest::prelude::*;
use scripture_core::Config;
use scripture_core::hash::blob_digest;
use scripture_core::lock::{LockEntry, Lockfile};
use scripture_core::resolve::SetProbe;
use scripture_core::status::{NoBlobs, lock_all, pending};
use scripture_core::workspace::{Roots, Workspace};

fn id_strategy() -> impl Strategy<Value = String> {
    proptest::collection::vec("[a-z][a-z0-9-]{0,6}", 1..4).prop_map(|segs| segs.join("/"))
}

fn workspace(files: &[(String, String)]) -> Workspace {
    let roots = Roots::from_paths("/r/scripture".into(), "/r".into(), "/r".into());
    let probe = SetProbe::new(files.iter().map(|(p, _)| format!("scripture/{p}")));
    Workspace::from_memory(Config::default(), roots, files.to_vec(), &probe)
}

proptest! {
    #[test]
    fn lock_round_trips_canonically(entries in proptest::collection::btree_map(id_strategy(), ("[ -~]{0,40}", proptest::collection::vec("[a-z/._-]{1,20}", 0..3)), 0..40)) {
        let mut lock = Lockfile::default();
        for (id, (content, code)) in &entries {
            let mut code = code.clone();
            code.sort();
            code.dedup();
            lock.set(id, LockEntry { digest: blob_digest(content), path: format!("{id}.md"), code });
        }
        let text = lock.to_canonical_string();
        let parsed = Lockfile::parse(&text).unwrap();
        prop_assert_eq!(&parsed, &lock);
        prop_assert_eq!(parsed.to_canonical_string(), text);
    }

    #[test]
    fn locking_everything_leaves_nothing_pending(files in proptest::collection::btree_map(id_strategy(), "[a-zA-Z ]{0,30}", 1..25)) {
        let files: Vec<(String, String)> = files.into_iter().map(|(id, body)| (format!("{id}.md"), format!("# T\n\n{body}\n"))).collect();
        let ws = workspace(&files);
        let lock = lock_all(&ws, &Lockfile::default());
        prop_assert!(pending(&ws, &lock, &NoBlobs).changes.is_empty());
    }

    #[test]
    fn pending_is_independent_of_input_order(files in proptest::collection::btree_map(id_strategy(), "[a-z ]{0,20}", 1..15), seed in any::<u64>()) {
        let files: Vec<(String, String)> = files.into_iter().map(|(id, body)| (format!("{id}.md"), format!("# T\n{body}\n"))).collect();
        let mut shuffled = files.clone();
        let n = shuffled.len();
        for i in 0..n {
            shuffled.swap(i, (seed as usize).wrapping_add(i * 7) % n);
        }
        let a = pending(&workspace(&files), &Lockfile::default(), &NoBlobs);
        let b = pending(&workspace(&shuffled), &Lockfile::default(), &NoBlobs);
        prop_assert_eq!(a.changes, b.changes);
    }
}
