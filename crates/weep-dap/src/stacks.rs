//! Parallel stacks: every thread's stack merged into the tree a
//! parallel-stacks view draws. Threads that run through the same frames
//! from the outermost one in share a group; where their next frames differ
//! the group ends and one child group per distinct next frame follows.
//! Pure data, so the merge is tested without an adapter.
//!
//! Frames match by function name and source file, not by line: two
//! threads waiting in the same function at different lines are one frame
//! of the group, each with its own [`StackFrame`] (its line, its id for
//! selecting it).

use crate::{StackFrame, ThreadStack};
use std::path::PathBuf;

/// A run of frames that the same threads share.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackGroup {
    /// The threads that run through every frame of the group (and of its
    /// ancestors), in the order the stacks were given.
    pub threads: Vec<i64>,
    /// The shared frames, outermost first (a view drawing stacks upwards
    /// shows them reversed).
    pub frames: Vec<GroupFrame>,
    /// Where the threads part, one group per distinct next frame, in the
    /// order their first thread was given. A thread whose innermost frame
    /// is the group's last is in no child.
    pub children: Vec<StackGroup>,
}

/// One frame of a [`StackGroup`]: a function and file, with each thread's
/// own frame there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupFrame {
    pub name: String,
    pub path: Option<PathBuf>,
    /// `(thread id, that thread's frame)`, in the group's thread order.
    pub frames: Vec<(i64, StackFrame)>,
}

impl StackGroup {
    /// The threads whose innermost frame is this group's last one.
    pub fn threads_ending_here(&self) -> Vec<i64> {
        self.threads
            .iter()
            .copied()
            .filter(|t| !self.children.iter().any(|c| c.threads.contains(t)))
            .collect()
    }
}

/// Merges the threads' stacks (each innermost first, as `stackTrace`
/// answers) into the parallel-stacks forest: one root group per distinct
/// outermost frame (a process's main thread starts in `_start`, the others
/// in `clone`), in the order of their first thread. Threads without frames
/// are left out.
pub fn parallel_stacks(stacks: &[ThreadStack]) -> Vec<StackGroup> {
    let members: Vec<(i64, Vec<&StackFrame>)> = stacks
        .iter()
        .filter(|s| !s.frames.is_empty())
        .map(|s| (s.thread.id, s.frames.iter().rev().collect()))
        .collect();
    let all: Vec<usize> = (0..members.len()).collect();
    split(&members, &all, 0)
}

fn same_function(a: &StackFrame, b: &StackFrame) -> bool {
    a.name == b.name && a.path == b.path
}

/// The groups of `which` (indexes into `members`) from frame `depth`
/// (counted from the outermost) on.
fn split(members: &[(i64, Vec<&StackFrame>)], which: &[usize], depth: usize) -> Vec<StackGroup> {
    // Partition by the frame at `depth`, in first-seen order.
    let mut parts: Vec<Vec<usize>> = Vec::new();
    for &i in which {
        let Some(frame) = members[i].1.get(depth) else {
            continue;
        };
        match parts
            .iter_mut()
            .find(|p| same_function(members[p[0]].1[depth], frame))
        {
            Some(p) => p.push(i),
            None => parts.push(vec![i]),
        }
    }
    parts
        .into_iter()
        .map(|part| group(members, part, depth))
        .collect()
}

/// One group: the frames from `depth` on that every thread of `part` has,
/// then the children where they part or some thread ends.
fn group(members: &[(i64, Vec<&StackFrame>)], part: Vec<usize>, depth: usize) -> StackGroup {
    let mut frames = Vec::new();
    let mut d = depth;
    loop {
        let first = members[part[0]].1[d];
        frames.push(GroupFrame {
            name: first.name.clone(),
            path: first.path.clone(),
            frames: part
                .iter()
                .map(|&i| (members[i].0, members[i].1[d].clone()))
                .collect(),
        });
        let next = d + 1;
        // The run goes on while every thread has a next frame and it is
        // the same function for all.
        let continues = part.iter().all(|&i| members[i].1.len() > next)
            && part
                .iter()
                .all(|&i| same_function(members[i].1[next], members[part[0]].1[next]));
        if !continues {
            break;
        }
        d = next;
    }
    StackGroup {
        threads: part.iter().map(|&i| members[i].0).collect(),
        frames,
        children: split(members, &part, d + 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Thread;

    fn frame(id: i64, name: &str, line: usize) -> StackFrame {
        StackFrame {
            id,
            name: name.into(),
            path: name
                .starts_with("watch::")
                .then(|| PathBuf::from("/src/watch.rs")),
            line,
            column: 0,
            presentation_hint: None,
        }
    }

    /// Innermost first, as `stackTrace` answers.
    fn stack(thread: i64, names: &[(&str, usize)]) -> ThreadStack {
        ThreadStack {
            thread: Thread {
                id: thread,
                name: "watch".into(),
            },
            frames: names
                .iter()
                .enumerate()
                .map(|(i, (n, l))| frame(thread * 100 + i as i64, n, *l))
                .collect(),
        }
    }

    const SPAWN: [(&str, usize); 4] = [
        ("watch::main::{{closure}}", 16),
        ("std::thread::lifecycle::spawn_unchecked::{{closure}}", 91),
        ("start_thread", 152),
        ("__clone3", 17),
    ];

    fn worker(thread: i64, inner: bool, line: usize) -> ThreadStack {
        let mut names = vec![
            ("__syscall_cancel_arch_end", 1),
            ("clock_nanosleep", 16),
            ("std::thread::functions::sleep", 39),
        ];
        if inner {
            names.push(("watch::inner", 36));
        }
        names.push(("watch::worker", line));
        names.extend(SPAWN);
        stack(thread, &names)
    }

    /// The `watch.rs` fixture of the lldb tests, stopped in `main` after
    /// the barrier: main alone, and three workers on `clone` sleeping,
    /// one of them a call deeper (through `inner`).
    #[test]
    fn threads_merge_where_their_stacks_agree() {
        let main = stack(
            1,
            &[
                ("watch::main", 19),
                ("std::rt::lang_start_internal", 36),
                ("main", 9),
                ("__libc_start_main", 42),
                ("_start", 13),
            ],
        );
        let stacks = vec![
            main,
            worker(2, true, 27),
            worker(3, false, 30),
            worker(4, false, 30),
        ];
        let forest = parallel_stacks(&stacks);
        assert_eq!(forest.len(), 2, "{forest:#?}");

        // main's own stack: one group, outermost first, nothing below.
        let m = &forest[0];
        assert_eq!(m.threads, vec![1]);
        assert_eq!(m.frames.first().unwrap().name, "_start");
        assert_eq!(m.frames.last().unwrap().name, "watch::main");
        assert_eq!(m.frames.len(), 5);
        assert!(m.children.is_empty());
        assert_eq!(m.threads_ending_here(), vec![1]);

        // The workers share the spawn frames down to `worker` ...
        let w = &forest[1];
        assert_eq!(w.threads, vec![2, 3, 4]);
        let names: Vec<&str> = w.frames.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "__clone3",
                "start_thread",
                "std::thread::lifecycle::spawn_unchecked::{{closure}}",
                "watch::main::{{closure}}",
                "watch::worker",
            ]
        );
        // ... each with its own line there (thread 2 calls `inner` at 27).
        let at_worker: Vec<(i64, usize)> = w.frames[4]
            .frames
            .iter()
            .map(|(t, f)| (*t, f.line))
            .collect();
        assert_eq!(at_worker, vec![(2, 27), (3, 30), (4, 30)]);
        assert_eq!(w.frames[4].path.as_deref(), Some("/src/watch.rs".as_ref()));
        assert!(w.threads_ending_here().is_empty());

        // Then they part: thread 2 through `inner`, 3 and 4 straight into
        // `sleep`; both runs end in the same syscall, as separate groups.
        assert_eq!(w.children.len(), 2);
        let a = &w.children[0];
        assert_eq!(a.threads, vec![2]);
        assert_eq!(a.frames[0].name, "watch::inner");
        assert_eq!(a.frames.last().unwrap().name, "__syscall_cancel_arch_end");
        let b = &w.children[1];
        assert_eq!(b.threads, vec![3, 4]);
        assert_eq!(b.frames[0].name, "std::thread::functions::sleep");
        assert_eq!(b.frames.len(), 3);
        assert!(b.children.is_empty());
        // Each thread's frame keeps its id, for selecting it.
        assert_eq!(b.frames[2].frames[1], (4, stacks[3].frames[0].clone()));
    }

    #[test]
    fn a_thread_ending_inside_a_group_splits_it() {
        // Thread 2 stopped in `a`; thread 1 went on into `b`.
        let stacks = vec![
            stack(1, &[("b", 3), ("a", 2), ("main", 1)]),
            stack(2, &[("a", 7), ("main", 1)]),
            ThreadStack {
                thread: Thread {
                    id: 3,
                    name: "gone".into(),
                },
                frames: Vec::new(),
            },
        ];
        let forest = parallel_stacks(&stacks);
        assert_eq!(forest.len(), 1);
        let g = &forest[0];
        assert_eq!(g.threads, vec![1, 2]);
        let names: Vec<&str> = g.frames.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["main", "a"]);
        assert_eq!(g.threads_ending_here(), vec![2]);
        assert_eq!(g.children.len(), 1);
        assert_eq!(g.children[0].threads, vec![1]);
        assert_eq!(g.children[0].frames[0].name, "b");
        assert!(parallel_stacks(&[]).is_empty());
    }

    #[test]
    fn the_same_name_in_another_file_is_another_frame() {
        let mut one = stack(1, &[("watch::f", 1), ("main", 1)]);
        let mut two = stack(2, &[("watch::f", 1), ("main", 1)]);
        one.frames[0].path = Some("/a.rs".into());
        two.frames[0].path = Some("/b.rs".into());
        let forest = parallel_stacks(&[one, two]);
        assert_eq!(forest[0].frames.len(), 1);
        assert_eq!(forest[0].children.len(), 2);
    }
}
