//! M12: what Goto lacked against every IDE's Search Everywhere (the
//! platform diff, section 5): run configurations, Git's branches and
//! commits, the Snapshots tool's snapshots and the file's snippets.
//!
//! Fleet's Goto tab lists files and symbols under one "Found" header; none
//! of these kinds is in it. So each comes as a group of its own under its
//! header, after "Found", the groups ordered by how well their best row
//! matches ([`Tier`]), a fixed order breaking ties; the branches lead the
//! whole list, above "Found", when one starts with the query
//! ([`branches_lead`]), as in both IDEs' All tab (the live pass of
//! 2026-12-07, `jetbrains-probe/platform/reports/01-common-tools-live.md`,
//! section 6). Enter on a branch only shows it, so leading is safe. In the Goto tab a
//! group shows at most [`GROUP_ROWS`] rows; WEEP's own titled list
//! (`weep/goto/git`) shows up to the panel's limit.
//!
//! Rule 4: a kind is read only once Goto is open and the query could match
//! it ([`wanted`]): the Git kinds start no `git` process for an empty
//! query, and the log is bounded ([`COMMIT_LIMIT`]).

use crate::fuzzy::{fuzzy_match, FuzzyMatch};

/// The rows one kind shows in the Goto tab (estimate: the IDEs show a few
/// per contributor with a "more" row; WEEP shows the best few).
pub const GROUP_ROWS: usize = 5;
/// The newest commits Goto reads (the log of HEAD), so a large repository
/// does not stall it (WEEP's own bound).
pub const COMMIT_LIMIT: usize = 5000;
/// The shortest hash prefix matched against a commit's id (git's own
/// shortest abbreviation).
pub const HASH_MIN: usize = 4;

/// The kinds, in the order that breaks a tie between groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    RunConfigurations,
    Branches,
    Snapshots,
    Snippets,
    Commits,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::RunConfigurations,
        Kind::Branches,
        Kind::Snapshots,
        Kind::Snippets,
        Kind::Commits,
    ];

    /// The group's header (WEEP's words: Fleet has no such group).
    pub fn header(self) -> &'static str {
        match self {
            Kind::RunConfigurations => "Run Configurations",
            Kind::Branches => "Branches",
            Kind::Snapshots => "Snapshots",
            Kind::Snippets => "Snippets",
            Kind::Commits => "Commits",
        }
    }

    /// Whether the kind's rows come from `git` (read off the main thread).
    pub fn is_git(self) -> bool {
        matches!(self, Kind::Branches | Kind::Commits)
    }
}

/// Whether a query could match any of these kinds, so that they are read:
/// not an empty one (Goto's empty list is the recent files).
pub fn wanted(query: &str) -> bool {
    !query.trim().is_empty()
}

/// How well a row matches, for ordering the groups: comparable across
/// kinds where the scores are not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    /// The query's letters in order, scattered.
    Scattered,
    /// The query as one run starting a word.
    Word,
    /// The text starts with the query (a hash prefix too).
    Prefix,
    /// The whole text is the query.
    Exact,
}

/// The tier of `query` against `text`, case-insensitive; None when the
/// query's letters are not in it in order.
pub fn tier(query: &str, text: &str) -> Option<Tier> {
    let q = query.trim().to_lowercase();
    let t = text.to_lowercase();
    if q.is_empty() {
        return None;
    }
    if t == q {
        return Some(Tier::Exact);
    }
    if t.starts_with(&q) {
        return Some(Tier::Prefix);
    }
    let word_start = t
        .match_indices(&q)
        .any(|(at, _)| t[..at].chars().last().is_none_or(|c| !c.is_alphanumeric()));
    if word_start {
        return Some(Tier::Word);
    }
    fuzzy_match(&q, &t).map(|_| Tier::Scattered)
}

/// The groups' order: by their best row's tier, best first, then
/// [`Kind`]'s order. `best` holds each non-empty group's best tier.
pub fn order_groups(best: &[(Kind, Tier)]) -> Vec<Kind> {
    let mut groups = best.to_vec();
    groups.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    groups.into_iter().map(|(k, _)| k).collect()
}

/// A row's match: on its name (with the matched letters), or else on its
/// detail (a snippet's description, a snapshot's time), worth less and
/// without letters to light in the name.
pub fn name_or_detail(query: &str, name: &str, detail: &str) -> Option<(FuzzyMatch, Tier)> {
    if let (Some(m), Some(t)) = (fuzzy_match(query, name), tier(query, name)) {
        return Some((m, t));
    }
    let m = fuzzy_match(query, detail)?;
    Some((
        FuzzyMatch {
            score: m.score - 1000,
            positions: Vec::new(),
        },
        Tier::Scattered,
    ))
}

/// How a commit matched: by its hash alone (the IDEs' Search Everywhere,
/// the live pass of 2026-12-07: a commit is found by a hash prefix, never
/// by its message, which found only text).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitMatch {
    pub score: i32,
    pub tier: Tier,
}

/// A commit whose id starts with `query`, at least [`HASH_MIN`] hex
/// digits, case-insensitive; the whole id is an exact match.
pub fn commit_match(query: &str, id: &str) -> Option<CommitMatch> {
    let q = query.trim().to_lowercase();
    if q.len() < HASH_MIN || !q.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    if !id.to_lowercase().starts_with(&q) {
        return None;
    }
    Some(CommitMatch {
        score: q.len() as i32,
        tier: if q.len() == id.len() {
            Tier::Exact
        } else {
            Tier::Prefix
        },
    })
}

/// Whether the branches lead the Goto tab's list, above "Found": a branch
/// whose name starts with the query or is it (the live pass: "feature" put
/// the branch `feature-x` first in All, before everything else).
pub fn branches_lead(best: Tier) -> bool {
    best >= Tier::Prefix
}

/// The best `limit` rows of `rows` by score, best first; equal scores keep
/// their order (a branch list's order, the log's newest first).
pub fn best<T>(mut rows: Vec<(i32, T)>, limit: usize) -> Vec<T> {
    rows.sort_by_key(|r| std::cmp::Reverse(r.0));
    rows.truncate(limit);
    rows.into_iter().map(|(_, t)| t).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_query_reads_nothing() {
        assert!(!wanted(""));
        assert!(!wanted("   "));
        assert!(wanted("ma"));
    }

    #[test]
    fn tiers_go_from_exact_to_scattered() {
        assert_eq!(tier("main", "main"), Some(Tier::Exact));
        assert_eq!(tier("MAIN", "main"), Some(Tier::Exact));
        assert_eq!(tier("feat", "feature/goto"), Some(Tier::Prefix));
        assert_eq!(tier("goto", "feature/goto"), Some(Tier::Word));
        assert_eq!(tier("oto", "feature/goto"), Some(Tier::Scattered));
        assert_eq!(tier("fg", "feature/goto"), Some(Tier::Scattered));
        assert_eq!(tier("xyz", "feature/goto"), None);
        assert_eq!(tier("", "main"), None);
    }

    #[test]
    fn groups_go_by_their_best_row_then_a_fixed_order() {
        let order = order_groups(&[
            (Kind::Commits, Tier::Word),
            (Kind::Branches, Tier::Exact),
            (Kind::RunConfigurations, Tier::Word),
            (Kind::Snippets, Tier::Scattered),
        ]);
        assert_eq!(
            order,
            vec![
                Kind::Branches,
                Kind::RunConfigurations,
                Kind::Commits,
                Kind::Snippets
            ]
        );
        // All alike: the fixed order, commits last.
        let order = order_groups(&[
            (Kind::Commits, Tier::Prefix),
            (Kind::Snapshots, Tier::Prefix),
            (Kind::RunConfigurations, Tier::Prefix),
        ]);
        assert_eq!(
            order,
            vec![Kind::RunConfigurations, Kind::Snapshots, Kind::Commits]
        );
    }

    #[test]
    fn a_commit_matches_by_a_hash_prefix_only() {
        let id = "3f9a2c41d0e5b6a7c8d9e0f1a2b3c4d5e6f7a8b9";
        let m = commit_match("3F9A2", id).unwrap();
        assert_eq!(m.tier, Tier::Prefix);
        assert_eq!(commit_match(id, id).unwrap().tier, Tier::Exact);
        // Too short, not the start of the id, or not hex.
        assert_eq!(commit_match("3f9", id), None);
        assert_eq!(commit_match("9a2c", id), None);
        assert_eq!(commit_match("parser", id), None);
        // A longer prefix scores higher.
        assert!(commit_match("3f9a2c", id).unwrap().score > m.score);
    }

    #[test]
    fn a_branch_that_starts_with_the_query_leads() {
        assert!(branches_lead(tier("feature", "feature-x").unwrap()));
        assert!(branches_lead(tier("main", "main").unwrap()));
        assert!(!branches_lead(tier("x", "feature-x").unwrap()));
        assert!(!branches_lead(tier("ftx", "feature-x").unwrap()));
    }

    #[test]
    fn a_name_beats_its_detail() {
        let (m, t) = name_or_detail("for", "for", "A for loop").unwrap();
        assert_eq!(t, Tier::Exact);
        assert_eq!(m.positions, vec![0, 1, 2]);
        let (d, t) = name_or_detail("loop", "for", "A for loop").unwrap();
        assert_eq!(t, Tier::Scattered);
        assert!(d.positions.is_empty());
        assert!(d.score < m.score);
        assert!(name_or_detail("zzz", "for", "A for loop").is_none());
    }

    #[test]
    fn the_best_rows_keep_their_order_among_equals() {
        let rows = vec![(1, "a"), (5, "b"), (5, "c"), (3, "d")];
        assert_eq!(best(rows.clone(), 3), vec!["b", "c", "d"]);
        assert_eq!(best(rows, 10).len(), 4);
    }
}
