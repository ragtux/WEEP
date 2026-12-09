//! A conflicted file's card in the Changed Files tab, to Fleet's form
//! (`docs/fleet-probe.md`, "Three-way diff" and "M10 forms: merge-editor";
//! the git probe's shots `merge-03`..`merge-17`, the merge-editor lane's
//! `merge-25`..`merge-28`). Under the card's header and its 6 px strip, a
//! 36 px row of `background.secondary` with one 22 px button per pane:
//! "Accept '<ours>' ⌄", "Merge Simple Changes", "Accept '<theirs>' ⌄". Then
//! three panes, each a third of the card, 2 px rules in the window's colour
//! between them: ours (its numbers at the pane's right edge), the result,
//! theirs. Rows are aligned: a pane with fewer lines in a change gets empty
//! rows.
//!
//! The result is a document of the merge, not of the work tree's file
//! ([`MergeResults`]: one per conflicted file's three stages, shared by
//! every card that shows it, kept while WEEP runs, and written beside the
//! repository in `.git/weep/` until the file is resolved). It starts as the
//! merge base's text, and the middle pane is an editor on it
//! (`editor/embed.rs`: a caret, typing, undo, the indent guides, the
//! editor's context menu), laid out at its full height with its filler rows
//! as the display map's interline blocks, so that it scrolls with the side
//! panes. The arrows, "Merge Simple Changes" and the Accept menus' second
//! rows edit that document, each as one undo step. The work tree's file
//! keeps git's markers until "Mark Resolved" writes the document's text
//! over it and adds it, as in Fleet, where the card's result and the file
//! opened by the pencil are two texts too (merge-28, merge-29).
//!
//! A conflict is washed `diff.conflict` in the three panes, a change one
//! side made alone `diff.modified` on that side and in the result, each
//! wash a rounded rect 6 inside its pane; typed into, a change stays so
//! (merge-27). On a change's first row "»" (ours) and "«" (theirs) stand in
//! the number column; once a side is taken the change is drawn resolved: no
//! wash, a line at its top on the sides, no arrows (merge-08, merge-25:
//! Fleet offers no second arrow; both sides are had by typing). The
//! result's rows that differ from the base carry a 3 px bar at the pane's
//! left edge (the result editor's line status, merge-25, merge-27).

use super::{lines, styled_side, DiffStop, DiffView, DiffViewEvent, Side};
use crate::assets::icon;
use crate::document::{Document, DocumentEvent};
use crate::editor::{EditorEvent, EditorView, Embed, TextMetrics};
use crate::skin::Cell;
use crate::theme::{Metrics, Theme};
use gpui::{
    canvas, div, prelude::*, px, App, Bounds, Context, ElementId, Entity, Global, Hsla,
    MouseButton, Pixels, SharedString, StyledText, Subscription,
};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
use weep_git::{
    ChunkKind, FileConflict, MarkPlan, Merge, MergeState, Repo, Resolution, Side as Which, Stages,
};
use weep_syntax::{Highlighter, Language};

/// How long the result waits after an edit before it is written to
/// `.git/weep/` (WEEP's own).
const SAVE_DELAY_MS: u64 = 300;

/// The results of the conflicted files being resolved: one document per
/// file's three stages, shared by every card that shows it and kept when a
/// tab closes (with its undo), until the file is resolved.
#[derive(Default)]
pub struct MergeResults {
    docs: HashMap<String, Entity<Document>>,
}

impl Global for MergeResults {}

/// The name a merge's result goes by: its three stages' blobs.
pub(super) fn stages_key(stages: &Stages) -> String {
    let id = |id: &Option<String>| id.clone().unwrap_or_else(|| "none".to_string());
    format!(
        "{}-{}-{}",
        id(&stages.base),
        id(&stages.ours),
        id(&stages.theirs)
    )
}

impl MergeResults {
    /// The result of these stages, made from `text` the first time.
    fn document(
        stages: &Stages,
        text: &str,
        language: Option<Language>,
        cx: &mut App,
    ) -> Entity<Document> {
        let key = stages_key(stages);
        if let Some(doc) = cx.default_global::<MergeResults>().docs.get(&key) {
            return doc.clone();
        }
        let doc = cx.new(|cx| {
            let settings = &cx.global::<crate::settings::AppSettings>().settings;
            let mut doc = Document::new(None, text, settings);
            doc.language = language;
            doc
        });
        cx.default_global::<MergeResults>()
            .docs
            .insert(key, doc.clone());
        doc
    }

    /// Forgets a result: its file was resolved.
    pub(super) fn forget(stages: &Stages, cx: &mut App) {
        cx.default_global::<MergeResults>()
            .docs
            .remove(&stages_key(stages));
    }
}

/// The editor on a card's result and what it watches.
pub(super) struct MergeEditor {
    pub stages: Stages,
    pub document: Entity<Document>,
    pub editor: Entity<EditorView>,
    /// Bumped by each edit: only the last one's text is written.
    save_generation: u64,
    _subscriptions: Vec<Subscription>,
}

/// One row of the three panes: the row of each text it shows, the region
/// it belongs to and its place in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Plan {
    pub ours: Option<usize>,
    pub result: Option<usize>,
    pub theirs: Option<usize>,
    pub region: usize,
    /// The row's index within its region.
    pub k: usize,
}

/// The rows of a merge: each region takes as many as its longest pane (a
/// change at least one, for its arrows); the shorter panes get empty rows.
/// Nothing folds (Fleet's card shows the whole file).
pub(super) fn plan(merge: &Merge) -> Vec<Plan> {
    let mut rows = Vec::new();
    for (ix, region) in merge.regions.iter().enumerate() {
        let chunk = &region.chunk;
        let n = chunk
            .ours
            .len()
            .max(chunk.theirs.len())
            .max(region.result.len())
            .max(usize::from(region.resolution.is_some()));
        let at =
            |range: &std::ops::Range<usize>, k: usize| (k < range.len()).then(|| range.start + k);
        for k in 0..n {
            rows.push(Plan {
                ours: at(&chunk.ours, k),
                result: at(&region.result, k),
                theirs: at(&chunk.theirs, k),
                region: ix,
                k,
            });
        }
    }
    rows
}

/// The result pane's empty rows as the hosted editor takes them: how many
/// stand before its first line, and after which line the others stand
/// (row, how many).
pub(super) fn fillers(plan: &[Plan]) -> (usize, Vec<(usize, usize)>) {
    let mut lead = 0;
    let mut after: Vec<(usize, usize)> = Vec::new();
    let mut last: Option<usize> = None;
    for row in plan {
        match (row.result, last) {
            (Some(r), _) => last = Some(r),
            (None, None) => lead += 1,
            (None, Some(r)) => match after.last_mut() {
                Some(entry) if entry.0 == r => entry.1 += 1,
                _ => after.push((r, 1)),
            },
        }
    }
    (lead, after)
}

/// The plan row each region starts at.
pub(super) fn region_starts(plan: &[Plan], regions: usize) -> Vec<usize> {
    let mut starts = vec![0; regions];
    let mut seen = vec![false; regions];
    for (ix, row) in plan.iter().enumerate() {
        if row.region < regions && !seen[row.region] {
            seen[row.region] = true;
            starts[row.region] = ix;
        }
    }
    starts
}

/// The runs of plan rows whose result line differs from the base (the
/// result pane's line-status bar): (first row, rows).
pub(super) fn bar_runs(plan: &[Plan], changed: &[bool]) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (ix, row) in plan.iter().enumerate() {
        if row
            .result
            .is_some_and(|r| changed.get(r).copied().unwrap_or(false))
        {
            match runs.last_mut() {
                Some((start, len)) if *start + *len == ix => *len += 1,
                _ => runs.push((ix, 1)),
            }
        }
    }
    runs
}

/// A wash's colour: `diff.conflict` or `diff.modified`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tone {
    Conflict,
    Modified,
}

/// How a region is drawn (ours, the result, theirs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Look {
    /// Each pane's wash and how many of the region's rows it covers.
    pub wash: [Option<(Tone, usize)>; 3],
    /// A change with a side taken: the line at its top on these side panes.
    pub line: Option<(Tone, [bool; 2])>,
    /// "»" on ours and "«" on theirs, on the first row.
    pub arrows: [bool; 2],
}

pub(super) fn look(merge: &Merge, region_ix: usize, binary: bool) -> Look {
    let region = &merge.regions[region_ix];
    let chunk = &region.chunk;
    if region.resolution.is_none() {
        return Look::default();
    }
    let sides = match chunk.kind {
        ChunkKind::Ours => [true, false],
        ChunkKind::Theirs => [false, true],
        _ => [true, true],
    };
    let tone = if chunk.kind == ChunkKind::Conflict {
        Tone::Conflict
    } else {
        Tone::Modified
    };
    // A side taken: resolved. The result's rows have no wash of their own
    // (merge-25: what merge-08 showed blue was the caret's line).
    if merge.is_taken(region_ix) {
        return Look {
            wash: [None; 3],
            line: Some((tone, sides)),
            arrows: [false, false],
        };
    }
    // An empty side of a change is one empty washed row.
    let rows = |len: usize| Some((tone, len.max(1)));
    Look {
        wash: [
            sides[0].then(|| rows(chunk.ours.len())).flatten(),
            rows(region.result.len()),
            sides[1].then(|| rows(chunk.theirs.len())).flatten(),
        ],
        line: None,
        arrows: if binary { [false, false] } else { sides },
    }
}

/// The same conflict with another result.
pub(super) fn with_result(conflict: &FileConflict, text: &str) -> FileConflict {
    let old = &conflict.merge;
    let (base, ours, theirs) = (old.base.concat(), old.ours.concat(), old.theirs.concat());
    let merge = if old.whole {
        Merge::whole(&base, &ours, &theirs, text)
    } else {
        Merge::new(&base, &ours, &theirs, text)
    };
    FileConflict {
        merge,
        ..conflict.clone()
    }
}

/// The names on the two Accept buttons: the stopped operation's sides
/// (Fleet: the current branch and the branch merged); without one (a stash
/// popped) git's own words for the stages, WEEP's estimate.
pub(super) fn names(state: Option<&MergeState>) -> [String; 2] {
    match state {
        Some(state) => [state.ours.clone(), state.theirs.clone()],
        None => ["ours".to_string(), "theirs".to_string()],
    }
}

/// What a control of the card does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeAct {
    /// An arrow: make a change this.
    Take(usize, Resolution),
    /// "Merge Simple Changes" (None), "Accept Non-Conflicting Changes from"
    /// a side.
    Simple(Option<Which>),
    /// "Accept All from 'X' And Mark As Resolved".
    AcceptAll(Which),
    /// "Mark Resolved".
    MarkResolved,
}

/// The rows of an Accept button's menu, Fleet's words (merge-05, -06,
/// -16): the label, whether it is enabled, what it does.
pub(super) fn accept_menu(merge: &Merge, side: Which, name: &str) -> Vec<(String, bool, MergeAct)> {
    vec![
        (
            format!("Accept All from '{name}' And Mark As Resolved"),
            true,
            MergeAct::AcceptAll(side),
        ),
        (
            format!("Accept Non-Conflicting Changes from '{name}'"),
            !merge.whole && merge.simple_left(Some(side)) > 0,
            MergeAct::Simple(Some(side)),
        ),
    ]
}

/// A conflicted file's card: what git holds for it, the result so far, the
/// three texts' lines in their syntax colours and the rows drawn.
pub(super) struct MergeCard {
    pub conflict: FileConflict,
    language: Option<Language>,
    ours: Vec<Side>,
    result: Vec<Side>,
    theirs: Vec<Side>,
    pub plan: Vec<Plan>,
    /// The result's rows that differ from the base.
    changed: Vec<bool>,
}

fn styled(
    text: &str,
    language: Option<Language>,
    highlighter: &mut Highlighter,
    theme: &Theme,
    cx: &App,
) -> Vec<Side> {
    let spans = language
        .map(|l| highlighter.highlight(l, text.as_bytes()))
        .unwrap_or_default();
    let all = lines(text);
    (0..all.len())
        .map(|r| styled_side(&all, &spans, r, theme, cx))
        .collect()
}

impl MergeCard {
    pub(super) fn build(
        conflict: FileConflict,
        language: Option<Language>,
        highlighter: &mut Highlighter,
        theme: &Theme,
        cx: &App,
    ) -> MergeCard {
        let merge = &conflict.merge;
        let ours = styled(&merge.ours.concat(), language, highlighter, theme, cx);
        let theirs = styled(&merge.theirs.concat(), language, highlighter, theme, cx);
        let result = styled(&merge.work.concat(), language, highlighter, theme, cx);
        MergeCard {
            plan: plan(merge),
            changed: merge.changed_rows(),
            conflict,
            language,
            ours,
            result,
            theirs,
        }
    }

    /// The result became `text` (an edit of its document).
    fn set_result(&mut self, text: &str, highlighter: &mut Highlighter, theme: &Theme, cx: &App) {
        self.conflict = with_result(&self.conflict, text);
        let merge = &self.conflict.merge;
        self.result = styled(&merge.work.concat(), self.language, highlighter, theme, cx);
        self.plan = plan(merge);
        self.changed = merge.changed_rows();
    }

    pub(super) fn rows_len(&self) -> usize {
        self.plan.len()
    }

    fn looks(&self) -> Vec<Look> {
        let merge = &self.conflict.merge;
        (0..merge.regions.len())
            .map(|r| look(merge, r, self.conflict.binary))
            .collect()
    }

    fn side(&self, pane: usize, row: &Plan) -> Option<&Side> {
        match pane {
            0 => row.ours.and_then(|r| self.ours.get(r)),
            1 => row.result.and_then(|r| self.result.get(r)),
            _ => row.theirs.and_then(|r| self.theirs.get(r)),
        }
    }
}

fn tone_bg(tone: Tone, theme: &Theme) -> Hsla {
    match tone {
        Tone::Conflict => theme.diff_conflict_bg,
        Tone::Modified => theme.diff_modified_bg,
    }
}

fn tone_line(tone: Tone, theme: &Theme) -> Hsla {
    match tone {
        Tone::Conflict => theme.diff_conflict_resolved,
        Tone::Modified => theme.diff_modified_resolved,
    }
}

impl DiffView {
    /// Whether the tab holds a conflict: Fleet then shows no checkbox
    /// anywhere (a merge commits everything).
    pub(super) fn merging(&self) -> bool {
        self.sources.iter().any(Self::is_conflict)
    }

    pub(super) fn is_conflict(source: &super::DiffSource) -> bool {
        source
            .entry
            .as_ref()
            .is_some_and(|e| e.status == weep_git::Status::Conflict)
    }

    /// The card of a conflict read from git: its result is the document of
    /// these stages (made from what was kept, or the base's text, the
    /// first time), with an editor on it.
    pub(super) fn merge_card(
        &mut self,
        key: &str,
        conflict: FileConflict,
        language: Option<Language>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> MergeCard {
        let conflict = if conflict.binary {
            conflict
        } else {
            self.ensure_merge_editor(key, &conflict, language, cx);
            let text = self.merge_editors[key].document.read(cx).buffer.text();
            if text == conflict.merge.text() {
                conflict
            } else {
                with_result(&conflict, &text)
            }
        };
        let card = MergeCard::build(conflict, language, &mut self.highlighter, theme, cx);
        self.embed_merge_editor(key, &card, cx);
        card
    }

    fn ensure_merge_editor(
        &mut self,
        key: &str,
        conflict: &FileConflict,
        language: Option<Language>,
        cx: &mut Context<Self>,
    ) {
        if self
            .merge_editors
            .get(key)
            .is_some_and(|e| e.stages == conflict.stages)
        {
            return;
        }
        let document =
            MergeResults::document(&conflict.stages, &conflict.merge.text(), language, cx);
        let editor = cx.new(|cx| {
            let mut e = EditorView::new(document.clone(), cx);
            e.bare = true;
            e
        });
        let watched = key.to_string();
        let subscriptions = vec![
            cx.subscribe(&document, move |this, _, event: &DocumentEvent, cx| {
                if matches!(event, DocumentEvent::Changed) {
                    this.merge_result_changed(&watched, cx);
                }
            }),
            cx.subscribe(&editor, |_, editor, event: &EditorEvent, cx| {
                if let EditorEvent::ContextMenu(position) = event {
                    cx.emit(DiffViewEvent::EditorMenu {
                        editor,
                        position: *position,
                    });
                }
            }),
        ];
        self.merge_editors.insert(
            key.to_string(),
            MergeEditor {
                stages: conflict.stages.clone(),
                document,
                editor,
                save_generation: 0,
                _subscriptions: subscriptions,
            },
        );
    }

    /// The hosted editor's gutter and filler rows for the card's rows.
    fn embed_merge_editor(&self, key: &str, card: &MergeCard, cx: &mut Context<Self>) {
        let Some(me) = self.merge_editors.get(key) else {
            return;
        };
        let m = *cx.global::<Metrics>();
        let (_, fillers) = fillers(&card.plan);
        let embed = Embed {
            number_right: m.diff_new_number_right,
            text_x: m.diff_new_text_x,
            fillers,
        };
        me.editor.update(cx, |e, cx| e.set_embed(Some(embed), cx));
    }

    /// The result's document was edited (here, in another card, or by an
    /// undo): the card follows, and the text is kept beside the repository.
    fn merge_result_changed(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(me) = self.merge_editors.get_mut(key) else {
            return;
        };
        let (text, file_text) = {
            let buffer = &me.document.read(cx).buffer;
            (buffer.text(), buffer.text_for_file())
        };
        let stages = me.stages.clone();
        me.save_generation += 1;
        let generation = me.save_generation;
        if let Some(repo) = self.repo.clone() {
            let watched = key.to_string();
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(SAVE_DELAY_MS))
                    .await;
                let current = this
                    .update(cx, |this, _| {
                        this.merge_editors
                            .get(&watched)
                            .is_some_and(|e| e.save_generation == generation)
                    })
                    .unwrap_or(false);
                if current {
                    cx.background_spawn(async move {
                        if let Err(e) = repo.save_result(&stages, &file_text) {
                            eprintln!("weep: {e:#}");
                        }
                    })
                    .await;
                }
            })
            .detach();
        }
        let theme = cx.global::<Theme>().clone();
        if let Some(card) = self.merges.get_mut(key) {
            card.set_result(&text, &mut self.highlighter, &theme, cx);
        }
        if let Some(card) = self.merges.get(key) {
            self.embed_merge_editor(key, card, cx);
        }
        cx.notify();
    }

    /// git on the background executor for one of the card's buttons; what
    /// fails is a notification, and either way the workspace reads git
    /// again. Once it is done the result of `stages` is forgotten.
    fn merge_git(
        &mut self,
        title: &'static str,
        stages: Stages,
        cx: &mut Context<Self>,
        op: impl FnOnce(&Repo) -> anyhow::Result<()> + Send + 'static,
    ) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { op(&repo).map_err(|e| format!("{e:#}")) })
                .await;
            let _ = this.update(cx, |_, cx| {
                match result {
                    Err(message) => cx.emit(DiffViewEvent::Failed {
                        title: title.into(),
                        message,
                    }),
                    Ok(()) => MergeResults::forget(&stages, cx),
                }
                cx.emit(DiffViewEvent::Changed);
            });
        })
        .detach();
    }

    /// Whether the work tree's file is open in an editor with edits not
    /// written yet: typed text the card must not replace.
    fn unsaved_in_editor(&self, path: &std::path::Path, cx: &App) -> bool {
        self.open_documents
            .as_ref()
            .and_then(|find| find(path, cx))
            .is_some_and(|doc| doc.read(cx).is_dirty())
    }

    /// The rows of the Accept menu of `side` on card `card`.
    pub fn merge_menu(&self, card: usize, side: Which) -> Vec<(String, bool, MergeAct)> {
        let Some(merge_card) = self.sources.get(card).and_then(|s| self.merges.get(&s.key)) else {
            return Vec::new();
        };
        let names = names(self.merge_state.as_ref());
        let name = &names[usize::from(side == Which::Theirs)];
        accept_menu(&merge_card.conflict.merge, side, name)
    }

    /// One of the card's controls. An arrow and "Merge Simple Changes"
    /// edit the result's document (one undo step each); the others end the
    /// conflict in git.
    pub fn merge_act(&mut self, card: usize, act: MergeAct, cx: &mut Context<Self>) {
        let Some(source) = self.sources.get(card) else {
            return;
        };
        let Some(path) = source.path.clone() else {
            return;
        };
        let key = source.key.clone();
        let name = source.title.clone();
        let Some(merge_card) = self.merges.get(&key) else {
            // A closed card has no result yet: the click opens it, and the
            // result it shows is marked by the next (the click did nothing
            // at all, M10 walkthrough; what Fleet does here is not seen).
            if act == MergeAct::MarkResolved
                && Self::is_conflict(source)
                && !self.expanded.contains(&key)
            {
                self.toggle_expanded(key, cx);
            }
            return;
        };
        let stages = merge_card.conflict.stages.clone();
        match act {
            MergeAct::Take(..) | MergeAct::Simple(_) => {
                let merge = &merge_card.conflict.merge;
                let text = match act {
                    MergeAct::Take(region, to) => merge.take(region, to),
                    MergeAct::Simple(side) => Some(merge.take_simple(side)),
                    _ => None,
                };
                let (Some(text), Some(me)) = (text, self.merge_editors.get(&key)) else {
                    return;
                };
                let text = weep_text::normalise_endings(&text).into_owned();
                me.document
                    .update(cx, |doc, cx| doc.edit(cx, |buffer| buffer.set_text(&text)));
            }
            MergeAct::AcceptAll(side) => {
                if self.unsaved_in_editor(&path, cx) {
                    if let MarkPlan::Refuse(message) = MarkPlan::unsaved(&name) {
                        cx.emit(DiffViewEvent::Failed {
                            title: "Cannot resolve the conflict".into(),
                            message,
                        });
                    }
                    return;
                }
                self.merge_git("Cannot resolve the conflict", stages, cx, move |repo| {
                    // A side's file replaces the work tree's: not over
                    // what was typed there.
                    let conflict = repo
                        .conflict(&path, None)?
                        .ok_or_else(|| anyhow::anyhow!("{} has no conflict", path.display()))?;
                    if !repo.work_untouched(&conflict)? {
                        anyhow::bail!(
                            "{name} was edited outside the card. Nothing was written. \
                             Undo the edits in the editor to take a side whole, or add \
                             the file with git to keep them."
                        );
                    }
                    repo.resolve_with(&path, side)?;
                    repo.drop_result(&conflict.stages);
                    Ok(())
                })
            }
            MergeAct::MarkResolved => {
                // The result's document as it stands: written when
                // anything was chosen or typed, else the file is added as
                // git left it (`Repo::mark_card_resolved`, Fleet's rule).
                let text = match self.merge_editors.get(&key) {
                    Some(me) => me.document.read(cx).buffer.text_for_file(),
                    None => merge_card.conflict.merge.text(),
                };
                if self.unsaved_in_editor(&path, cx) {
                    if let MarkPlan::Refuse(message) = MarkPlan::unsaved(&name) {
                        cx.emit(DiffViewEvent::Failed {
                            title: "Cannot mark as resolved".into(),
                            message,
                        });
                    }
                    return;
                }
                self.merge_git("Cannot mark as resolved", stages, cx, move |repo| {
                    repo.mark_card_resolved(&path, &text, &name)
                })
            }
        }
    }

    /// A 22 px secondary button of the panes' header; `enabled` false is
    /// Fleet's disabled form (the border alone).
    fn pane_button(
        id: ElementId,
        label: String,
        dropdown: bool,
        enabled: bool,
        focused: bool,
        theme: &Theme,
        m: &Metrics,
    ) -> gpui::Stateful<gpui::Div> {
        if !enabled {
            return super::disabled_button(id, label.into(), theme, m).h(px(m.merge_button));
        }
        crate::dialog::button(
            id,
            label.into(),
            crate::dialog::ButtonKind::Secondary,
            focused,
            theme,
            m,
        )
        .h(px(m.merge_button))
        .when(dropdown, |d| {
            d.child(div().ml(px(m.merge_chevron_gap)).child(icon(
                "expui/general/chevronDown",
                m.icon_size,
                theme.icon_primary,
            )))
        })
    }

    /// The 2 px rule between two panes, in the window's colour.
    fn pane_rule(theme: &Theme, m: &Metrics) -> gpui::Div {
        div()
            .w(px(m.diff_separator))
            .flex_shrink_0()
            .bg(theme.background_primary)
    }

    /// The three panes of an open conflicted card under their buttons.
    pub(super) fn merge_body(
        &self,
        ix: usize,
        card: &MergeCard,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let merge = &card.conflict.merge;
        let looks = card.looks();
        let names = names(self.merge_state.as_ref());
        let accept = |pane: usize, side: Which| {
            // Where the button is, for its menu to hang under it.
            let bounds: Rc<std::cell::Cell<Bounds<Pixels>>> = Rc::default();
            let seen = bounds.clone();
            let entity = cx.entity();
            let k = usize::from(side == Which::Theirs);
            let shared = (self.cursor == Some(ix)).then(|| self.stops.accept_at.clone());
            let button = Self::pane_button(
                ElementId::NamedInteger(format!("merge-accept-{ix}").into(), pane as u64),
                format!("Accept '{}'", names[k]),
                true,
                true,
                self.rings(ix, DiffStop::Accept(k)),
                theme,
                m,
            )
            .relative()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, _, _| {
                        seen.set(bounds);
                        if let Some(shared) = &shared {
                            let mut all = shared.get();
                            all[k] = bounds;
                            shared.set(all);
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            );
            self.card_stop(
                ix,
                DiffStop::Accept(k),
                button,
                move |this, cx| this.press_accept(ix, k, cx),
                cx,
            )
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let position = bounds.get().bottom_left();
                entity.update(cx, |_, cx| {
                    cx.emit(DiffViewEvent::MergeMenu {
                        position,
                        card: ix,
                        side,
                    })
                });
            })
        };
        let simple = !merge.whole && merge.simple_left(None) > 0;
        let simple_entity = cx.entity();
        let merge_simple = Self::pane_button(
            ElementId::NamedInteger("merge-simple".into(), ix as u64),
            "Merge Simple Changes".to_string(),
            false,
            simple,
            self.rings(ix, DiffStop::Simple),
            theme,
            m,
        )
        .when(simple, |d| {
            d.on_click(move |_, _, cx| {
                cx.stop_propagation();
                simple_entity.update(cx, |this, cx| {
                    this.merge_act(ix, MergeAct::Simple(None), cx)
                });
            })
        });
        let merge_simple = if simple {
            self.card_stop(
                ix,
                DiffStop::Simple,
                merge_simple,
                move |this, cx| this.merge_act(ix, MergeAct::Simple(None), cx),
                cx,
            )
        } else {
            merge_simple
        };
        let slot = |button: gpui::Stateful<gpui::Div>| {
            div()
                .flex_1()
                .min_w_0()
                .pl(px(m.merge_button_inset))
                .flex()
                .items_center()
                .overflow_hidden()
                .child(button)
        };
        let header = div()
            .h(px(m.merge_pane_header))
            .flex_shrink_0()
            .flex()
            .items_stretch()
            .bg(theme.background_secondary)
            .font_family(theme.ui_font.clone())
            .text_size(px(m.ui_font_size))
            .child(slot(accept(0, Which::Ours)))
            .child(Self::pane_rule(theme, m))
            .child(slot(merge_simple))
            .child(Self::pane_rule(theme, m))
            .child(slot(accept(2, Which::Theirs)));
        // The rows are the editor's: its line height (22 at Fleet's
        // default font, as the diff's rows).
        let tm = TextMetrics::current(cx);
        let row_h = tm.line_height;
        let column =
            |pane: usize| {
                div().flex_1().min_w_0().flex().flex_col().children(
                    card.plan.iter().enumerate().map(|(r, row)| {
                        self.merge_cell(ix, r, row, pane, card, &looks, row_h, theme, m, cx)
                    }),
                )
            };
        let key = &self.sources[ix].key;
        if let Some(me) = self.merge_editors.get(key) {
            // The tab scrolls to the caret the result's keys moved.
            if let Some((top, bottom)) = me.editor.read(cx).take_embed_reveal() {
                crate::editor::follow_in(&self.scroll, top, bottom, px(row_h));
            }
        }
        let middle = match self.merge_editors.get(key) {
            Some(me) => self.result_pane(card, &looks, me, row_h, theme, m),
            None => column(1).into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .flex()
                    .items_stretch()
                    .font_family(theme.mono_font.clone())
                    .text_size(px(tm.font_size))
                    .line_height(px(row_h))
                    .child(column(0))
                    .child(Self::pane_rule(theme, m))
                    .child(middle)
                    .child(Self::pane_rule(theme, m))
                    .child(column(2)),
            )
            .into_any_element()
    }

    /// The result pane: the editor on the result's document over the
    /// washes and the line-status bar, its first filler rows above it.
    fn result_pane(
        &self,
        card: &MergeCard,
        looks: &[Look],
        me: &MergeEditor,
        row_h: f32,
        theme: &Theme,
        m: &Metrics,
    ) -> gpui::AnyElement {
        let n = card.plan.len();
        let (lead, _) = fillers(&card.plan);
        let starts = region_starts(&card.plan, looks.len());
        let washes = looks.iter().enumerate().filter_map(|(region, look)| {
            let (tone, rows) = look.wash[1]?;
            Some(
                div()
                    .absolute()
                    .top(px(starts[region] as f32 * row_h))
                    .h(px(rows as f32 * row_h))
                    .left(px(m.merge_wash_inset))
                    .right(px(m.merge_wash_inset))
                    .rounded(px(m.merge_wash_radius))
                    .bg(tone_bg(tone, theme)),
            )
        });
        let bars = bar_runs(&card.plan, &card.changed)
            .into_iter()
            .map(|(start, rows)| {
                div()
                    .absolute()
                    .top(px(start as f32 * row_h))
                    .h(px(rows as f32 * row_h))
                    .left_0()
                    .w(px(m.merge_bar))
                    .bg(theme.git_modified_bg)
            });
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(n as f32 * row_h))
            .children(washes)
            .children(bars)
            .child(
                div()
                    .absolute()
                    .top(px(lead as f32 * row_h))
                    .left_0()
                    .right_0()
                    .h(px(n.saturating_sub(lead) as f32 * row_h))
                    .child(me.editor.clone()),
            )
            .into_any_element()
    }

    /// "»" or "«": about 8 px in `text.primary`, a 15 x 16 square on hover.
    fn merge_arrow(
        id: ElementId,
        glyph: &'static str,
        card: usize,
        act: MergeAct,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let entity = cx.entity();
        div()
            .id(id)
            .w(px(m.merge_arrow_width))
            .h(px(m.merge_arrow_height))
            .flex_shrink_0()
            .rounded(px(3. * m.zoom))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(theme.ghost_hovered))
            .font_family(theme.ui_font.clone())
            .text_size(px(m.ui_font_size))
            .line_height(px(m.merge_arrow_height))
            .text_color(theme.text_primary)
            .child(glyph)
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                entity.update(cx, |this, cx| this.merge_act(card, act, cx));
            })
    }

    /// One row of a pane drawn as rows (the sides; the result too when it
    /// has no editor, a file of bytes).
    #[allow(clippy::too_many_arguments)]
    fn merge_cell(
        &self,
        ix: usize,
        r: usize,
        row: &Plan,
        pane: usize,
        card: &MergeCard,
        looks: &[Look],
        row_h: f32,
        theme: &Theme,
        m: &Metrics,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let look = looks[row.region];
        let first = row.k == 0;
        let side = card.side(pane, row);
        let arrow = match pane {
            0 if first && look.arrows[0] => Some(("»", Resolution::Ours)),
            2 if first && look.arrows[1] => Some(("«", Resolution::Theirs)),
            _ => None,
        }
        .map(|(glyph, to)| {
            Self::merge_arrow(
                ElementId::NamedInteger(format!("merge-arrow-{ix}-{pane}").into(), r as u64),
                glyph,
                ix,
                MergeAct::Take(row.region, to),
                theme,
                m,
                cx,
            )
            // Centred 22 from the pane's inner edge: 2 past the
            // numbers' edge on ours, 5.83 short of it on theirs.
            .mr(px(if pane == 0 {
                m.merge_left_number_right + m.merge_arrow_width / 2. - m.merge_arrow_center
            } else {
                m.diff_new_number_right - m.merge_arrow_center - m.merge_arrow_width / 2.
            }))
        });
        let column = div()
            .w(px(m.diff_number_width))
            .h(px(row_h))
            .flex_shrink_0()
            .flex()
            .justify_end()
            .items_center()
            .text_color(theme.line_number)
            .map(|d| match (arrow, side) {
                (Some(arrow), _) => d.child(arrow),
                (None, Some(side)) => d.child(SharedString::from(side.number.to_string())),
                (None, None) => d,
            });
        let text = side.map(|side| {
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_color(theme.editor_text)
                .child(StyledText::new(side.text.clone()).with_runs(side.runs.clone()))
        });
        let wash = look.wash[pane].filter(|(_, rows)| row.k < *rows);
        let line = look
            .line
            .filter(|(_, panes)| first && pane != 1 && panes[pane / 2]);
        let text_of = side.map(|s| s.text.to_string()).unwrap_or_default();
        let menu = cx.entity();
        let cell = div()
            .id(ElementId::NamedInteger(
                format!("merge-cell-{ix}-{pane}").into(),
                r as u64,
            ))
            .relative()
            .h(px(row_h))
            .flex_shrink_0()
            .flex()
            .items_start()
            .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                let position = event.position;
                let text = text_of.clone();
                menu.update(cx, |_, cx| {
                    cx.emit(DiffViewEvent::ContextMenu { position, text })
                });
            })
            .children(wash.map(|(tone, rows)| {
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(m.merge_wash_inset))
                    .right(px(m.merge_wash_inset))
                    .bg(tone_bg(tone, theme))
                    .when(row.k == 0, |d| d.rounded_t(px(m.merge_wash_radius)))
                    .when(row.k + 1 == rows, |d| d.rounded_b(px(m.merge_wash_radius)))
            }))
            .children(line.map(|(tone, _)| {
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(m.merge_resolved_line))
                    .bg(tone_line(tone, theme))
            }));
        if pane == 0 {
            cell.pl(px(m.merge_text_x))
                .child(text.unwrap_or_else(|| div().flex_1()))
                .child(column.mr(px(m.merge_left_number_right)))
                .into_any_element()
        } else {
            cell.child(column.ml(px(m.diff_new_number_right - m.diff_number_width)))
                .children(text.map(|t| t.ml(px(m.diff_new_text_x - m.diff_new_number_right))))
                .into_any_element()
        }
    }

    // ---- the tui skin --------------------------------------------------------

    /// The three panes in cells, `inner` wide: a row of the panes' buttons
    /// (`[ Accept 'main' ▾ ]`, `[ Merge Simple Changes ]`), then the rows;
    /// how many rows that is, and the body columns of the two rules. Ours'
    /// numbers stand at its pane's right edge; "»" and "«" take a side from
    /// the number cells of a change's first row. The result is drawn as
    /// rows of its document's text: the tui skin does not host the editor
    /// (a gap, `docs/tui-skin.md`).
    pub(super) fn tui_merge(
        &self,
        ix: usize,
        card: &MergeCard,
        inner: usize,
        cell: Cell,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> (gpui::AnyElement, usize, Vec<usize>) {
        let merge = &card.conflict.merge;
        let looks = card.looks();
        let side = inner.saturating_sub(2) / 3;
        let widths = [side, side, inner.saturating_sub(2 + 2 * side)];
        let rules = vec![widths[0], widths[0] + 1 + widths[1]];
        let digits = [card.ours.len(), card.result.len(), card.theirs.len()]
            .into_iter()
            .max()
            .unwrap_or(1)
            .max(1)
            .to_string()
            .len()
            .max(3);
        let gap = || div().w(px(cell.w)).flex_shrink_0();
        let pane = |w: usize, wash: Option<Hsla>| {
            div()
                .w(cell.cols(w))
                .h(px(cell.h))
                .flex_shrink_0()
                .flex()
                .overflow_hidden()
                .whitespace_nowrap()
                .when_some(wash, |d, w| d.bg(w))
        };
        let names = names(self.merge_state.as_ref());
        let accept = |p: usize, which: Which| {
            let entity = cx.entity();
            crate::skin::button(
                ElementId::NamedInteger(format!("tui-merge-accept-{ix}").into(), p as u64),
                &format!("Accept '{}' ▾", names[p / 2]),
                false,
                theme,
                cell,
            )
            .on_click(move |event, _, cx| {
                let position = event.position();
                entity.update(cx, |_, cx| {
                    cx.emit(DiffViewEvent::MergeMenu {
                        position,
                        card: ix,
                        side: which,
                    })
                });
            })
        };
        let simple = !merge.whole && merge.simple_left(None) > 0;
        let simple_entity = cx.entity();
        let merge_simple = crate::skin::button(
            ElementId::NamedInteger("tui-merge-simple".into(), ix as u64),
            "Merge Simple Changes",
            false,
            theme,
            cell,
        )
        .when(!simple, |d| d.text_color(theme.text_disabled))
        .when(simple, |d| {
            d.on_click(move |_, _, cx| {
                simple_entity.update(cx, |this, cx| {
                    this.merge_act(ix, MergeAct::Simple(None), cx)
                })
            })
        });
        let header = div()
            .h(px(cell.h))
            .flex_shrink_0()
            .flex()
            .child(
                pane(widths[0], None)
                    .child(gap())
                    .child(accept(0, Which::Ours)),
            )
            .child(gap())
            .child(pane(widths[1], None).child(gap()).child(merge_simple))
            .child(gap())
            .child(
                pane(widths[2], None)
                    .child(gap())
                    .child(accept(2, Which::Theirs)),
            );
        let rows = card.plan.iter().enumerate().map(|(r, row)| {
            let look = looks[row.region];
            let first = row.k == 0;
            let text_of = [1, 0, 2]
                .into_iter()
                .find_map(|p| card.side(p, row))
                .map(|s| s.text.to_string())
                .unwrap_or_default();
            let menu = cx.entity();
            let mut line = div()
                .id(ElementId::NamedInteger(
                    format!("tui-merge-row-{ix}").into(),
                    r as u64,
                ))
                .h(px(cell.h))
                .flex_shrink_0()
                .flex()
                .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                    let position = event.position;
                    let text = text_of.clone();
                    menu.update(cx, |_, cx| {
                        cx.emit(DiffViewEvent::ContextMenu { position, text })
                    });
                });
            for (p, &width) in widths.iter().enumerate() {
                let side = card.side(p, row);
                if p > 0 {
                    line = line.child(gap());
                }
                let arrow = match p {
                    0 if first && look.arrows[0] => Some(("»", Resolution::Ours)),
                    2 if first && look.arrows[1] => Some(("«", Resolution::Theirs)),
                    _ => None,
                };
                let number = div()
                    .w(cell.cols(digits))
                    .flex_shrink_0()
                    .flex()
                    .justify_end()
                    .map(|d| match (arrow, side) {
                        (Some((glyph, to)), _) => {
                            let entity = cx.entity();
                            let act = MergeAct::Take(row.region, to);
                            d.child(
                                div()
                                    .id(ElementId::NamedInteger(
                                        format!("tui-merge-arrow-{ix}-{p}").into(),
                                        r as u64,
                                    ))
                                    .w(cell.cols(digits))
                                    .flex()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(theme.text_primary)
                                    .hover(|s| s.bg(theme.list_bg_hovered))
                                    .on_click(move |_, _, cx| {
                                        entity.update(cx, |this, cx| this.merge_act(ix, act, cx))
                                    })
                                    .child(glyph),
                            )
                        }
                        (None, Some(side)) => d
                            .text_color(theme.line_number)
                            .child(SharedString::from(side.number.to_string())),
                        (None, None) => d,
                    });
                let text = div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_color(theme.editor_text)
                    .children(side.map(|side| {
                        StyledText::new(side.text.clone()).with_runs(side.runs.clone())
                    }));
                let wash = look.wash[p]
                    .filter(|(_, rows)| row.k < *rows)
                    .map(|(tone, _)| tone_bg(tone, theme));
                // Ours: the text, then its numbers at the pane's right edge.
                line = line.child(if p == 0 {
                    pane(width, wash)
                        .child(gap())
                        .child(text)
                        .child(number)
                        .child(gap())
                } else {
                    pane(width, wash).child(number).child(gap()).child(text)
                });
            }
            line.into_any_element()
        });
        let body = div()
            .flex()
            .flex_col()
            .child(header)
            .children(rows)
            .into_any_element();
        (body, card.rows_len() + 1, rules)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "1\n2\n3\n4\n5\n6\n";
    const OURS: &str = "1\nours\n3\n4\n5\n6\n";
    const THEIRS: &str = "1\ntheirs a\ntheirs b\n3\n4\nfive\n6\n";

    fn row(ours: usize, result: usize, theirs: usize, region: usize, k: usize) -> Plan {
        let some = |n: usize| (n != usize::MAX).then_some(n);
        Plan {
            ours: some(ours),
            result: some(result),
            theirs: some(theirs),
            region,
            k,
        }
    }
    const NO: usize = usize::MAX;

    #[test]
    fn plans_aligned_rows_and_draws_fleets_states() {
        // The result starts as the base: 1; the conflict (theirs one line
        // longer, a filler row on ours and the result); 3 4; theirs' own
        // change; 6. Nothing folds.
        let merge = Merge::new(BASE, OURS, THEIRS, BASE);
        let rows = plan(&merge);
        assert_eq!(
            rows,
            vec![
                row(0, 0, 0, 0, 0),
                row(1, 1, 1, 1, 0),
                row(NO, NO, 2, 1, 1),
                row(2, 2, 3, 2, 0),
                row(3, 3, 4, 2, 1),
                row(4, 4, 5, 3, 0),
                row(5, 5, 6, 4, 0),
            ]
        );
        // The editor's filler: one row after the result's row 1.
        assert_eq!(fillers(&rows), (0, vec![(1, 1)]));
        assert_eq!(region_starts(&rows, 5), vec![0, 1, 3, 5, 6]);
        assert_eq!(look(&merge, 0, false), Look::default());
        // A conflict: washed in the three panes over each pane's own rows,
        // both arrows.
        assert_eq!(
            look(&merge, 1, false),
            Look {
                wash: [
                    Some((Tone::Conflict, 1)),
                    Some((Tone::Conflict, 1)),
                    Some((Tone::Conflict, 2))
                ],
                line: None,
                arrows: [true, true],
            }
        );
        // Theirs' own change: `diff.modified` on theirs and the result, "«".
        assert_eq!(
            look(&merge, 3, false),
            Look {
                wash: [None, Some((Tone::Modified, 1)), Some((Tone::Modified, 1))],
                line: None,
                arrows: [false, true],
            }
        );
        // Theirs taken for the conflict: no wash anywhere (merge-25), a
        // line on both sides, no arrows; the two new rows carry the bar.
        let merge = Merge::new(
            BASE,
            OURS,
            THEIRS,
            &merge.take(1, Resolution::Theirs).unwrap(),
        );
        let rows = plan(&merge);
        assert_eq!(rows[2], row(NO, 2, 2, 1, 1));
        // The result has theirs' two rows now: no filler left.
        assert_eq!(fillers(&rows), (0, Vec::new()));
        assert_eq!(
            look(&merge, 1, false),
            Look {
                wash: [None; 3],
                line: Some((Tone::Conflict, [true, true])),
                arrows: [false, false],
            }
        );
        assert_eq!(bar_runs(&rows, &merge.changed_rows()), vec![(1, 2)]);
        // "Merge Simple Changes" takes theirs' own change.
        let merge = Merge::new(BASE, OURS, THEIRS, &merge.take_simple(None));
        assert_eq!(
            look(&merge, 3, false).line,
            Some((Tone::Modified, [false, true]))
        );
        assert_eq!(merge.simple_left(None), 0);
        let chosen = |m: &Merge| weep_git::conflict::result_chosen(&m.base, &m.text());
        assert!(chosen(&merge));
        assert!(!chosen(&Merge::new(BASE, OURS, THEIRS, BASE)));
    }

    #[test]
    fn a_conflict_typed_into_stays_a_conflict() {
        // Fleet's merge-27: typed rows keep the conflict's wash and both
        // arrows, and carry the bar.
        let typed = "1\n2 typed\nmore\n3\n4\n5\n6\n";
        let merge = Merge::new(BASE, OURS, THEIRS, typed);
        let l = look(&merge, 1, false);
        assert_eq!(l.wash[1], Some((Tone::Conflict, 2)));
        assert_eq!(l.arrows, [true, true]);
        let rows = plan(&merge);
        // Ours has one row, the result two, theirs two: ours' filler.
        assert_eq!(rows[2], row(NO, 2, 2, 1, 1));
        assert_eq!(fillers(&rows), (0, Vec::new()));
        assert_eq!(bar_runs(&rows, &merge.changed_rows()), vec![(1, 2)]);
        // An arrow still takes a side, over what was typed.
        let ours = merge.take(1, Resolution::Ours).unwrap();
        assert_eq!(ours, "1\nours\n3\n4\n5\n6\n");
    }

    #[test]
    fn a_side_without_the_file_is_one_empty_washed_row() {
        // Deleted by them: ours' two lines against nothing, the base in the middle.
        let merge = Merge::whole("a\nb\n", "a\nB\n", "", "a\nb\n");
        assert_eq!(plan(&merge), vec![row(0, 0, NO, 0, 0), row(1, 1, NO, 0, 1)]);
        let l = look(&merge, 0, false);
        assert_eq!(l.wash[2], Some((Tone::Conflict, 1)));
        assert_eq!(l.arrows, [true, true]);
        // Both added: the result is one empty row, before the editor's
        // first line.
        let merge = Merge::whole("", "x\n", "y\n", "");
        assert_eq!(plan(&merge), vec![row(0, NO, 0, 0, 0)]);
        assert_eq!(fillers(&plan(&merge)), (1, Vec::new()));
        assert_eq!(look(&merge, 0, false).wash[1], Some((Tone::Conflict, 1)));
        // Bytes: nothing to take by rows.
        assert_eq!(
            look(&Merge::whole("", "", "", ""), 0, true).arrows,
            [false; 2]
        );
    }

    #[test]
    fn words_the_accept_menu_as_fleet_does() {
        let merge = Merge::new(BASE, OURS, THEIRS, BASE);
        let state = MergeState {
            operation: weep_git::Operation::Merge,
            ours: "main".into(),
            theirs: "feature".into(),
            subject: String::new(),
        };
        let names = names(Some(&state));
        assert_eq!(names, ["main", "feature"]);
        let menu = accept_menu(&merge, Which::Ours, &names[0]);
        assert_eq!(menu[0].0, "Accept All from 'main' And Mark As Resolved");
        assert_eq!(menu[1].0, "Accept Non-Conflicting Changes from 'main'");
        // Ours made no change alone: the second row is disabled.
        assert!(menu[0].1 && !menu[1].1);
        let menu = accept_menu(&merge, Which::Theirs, &names[1]);
        assert_eq!(menu[1].0, "Accept Non-Conflicting Changes from 'feature'");
        assert!(menu[1].1);
        assert_eq!(menu[1].2, MergeAct::Simple(Some(Which::Theirs)));
    }
}
