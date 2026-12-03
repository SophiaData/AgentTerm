use std::collections::BTreeSet;

use crate::managed_tasks::{WorkItem, paths_overlap};

pub(super) fn ready_batch(items: &[WorkItem], done: &BTreeSet<String>) -> Vec<usize> {
    let mut eligible: Vec<usize> = (0..items.len())
        .filter(|&i| {
            let item = &items[i];
            !done.contains(&item.id) && item.depends_on.iter().all(|dep| done.contains(dep))
        })
        .collect();
    eligible.sort_by(|&a, &b| items[a].id.cmp(&items[b].id));

    let mut selected = Vec::new();
    for index in eligible {
        if selected.len() == 2 {
            break;
        }
        if selected
            .iter()
            .all(|&other| !paths_collide(&items[index], &items[other]))
        {
            selected.push(index);
        }
    }
    selected
}

fn paths_collide(a: &WorkItem, b: &WorkItem) -> bool {
    for a_path in a.write_paths.iter().chain(a.outputs.iter()) {
        for b_path in b.write_paths.iter().chain(b.outputs.iter()) {
            if paths_overlap(a_path, b_path) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, deps: &[&str], writes: &[&str], outputs: &[&str]) -> WorkItem {
        let owned = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        WorkItem {
            id: id.into(),
            goal: format!("goal {id}"),
            role: "worker".into(),
            depends_on: owned(deps),
            write_paths: owned(writes),
            outputs: owned(outputs),
            criterion_ids: Vec::new(),
        }
    }

    fn done(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn roots_run_together_and_a_dependent_waits() {
        let items = vec![
            item("A", &[], &["src/a"], &["out/a"]),
            item("B", &[], &["src/b"], &["out/b"]),
            item("C", &["A", "B"], &["src/c"], &["out/c"]),
        ];
        assert_eq!(ready_batch(&items, &done(&[])), vec![0, 1]);
        assert_eq!(ready_batch(&items, &done(&["A"])), vec![1]);
        assert_eq!(ready_batch(&items, &done(&["A", "B"])), vec![2]);
    }

    #[test]
    fn windows_case_and_prefix_collisions_are_conservative() {
        let colliding = vec![
            item("a", &[], &["Build/Out"], &[]),
            item("b", &[], &["build/out/Nested.rs"], &[]),
        ];
        assert_eq!(ready_batch(&colliding, &done(&[])), vec![0]);

        let distinct = vec![
            item("a", &[], &["src/foo"], &["out/a"]),
            item("b", &[], &["src/foobar"], &["out/b"]),
        ];
        assert_eq!(ready_batch(&distinct, &done(&[])), vec![0, 1]);
    }
}
