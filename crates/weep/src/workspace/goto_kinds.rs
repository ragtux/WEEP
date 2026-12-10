//! M12 (lane 8): the workspace's side of Goto's run configurations, Git
//! branches and commits, and snapshots (`goto/kinds.rs` lists them): what
//! the panel is handed when it opens, and what Enter on each row does.
//! Nothing here starts a process when Goto opens: run.json is read, the
//! snapshot list is the tool's, and the repository is only handed over.

use super::*;
use crate::goto::{GotoMode, RunRow};

impl Workspace {
    /// run.json's rows with the Run & Debug popup's recents marked; none
    /// without the file (rule 4). A file that does not parse gives none
    /// here (the popup says why).
    pub(super) fn goto_run_rows(&self, cx: &App) -> Vec<RunRow> {
        let configs = self.run_configurations(cx).unwrap_or_default();
        let unrunnable = weep_run::unrunnable(&configs);
        configs
            .iter()
            .zip(unrunnable)
            // A row its `dependsOn` keeps from starting is greyed in the
            // popup; Goto has no disabled rows, so it is left out.
            .filter(|(_, off)| !off)
            .map(|(c, _)| RunRow {
                name: c.name.clone(),
                kind: c.kind.clone(),
                recent: self.recent_runs.contains(&c.name),
            })
            .collect()
    }

    /// The snapshots the Snapshots tool has read, newest first.
    pub(super) fn goto_snapshots(&self, cx: &App) -> Vec<weep_history::Snapshot> {
        self.history.snapshots.read(cx).snapshots().to_vec()
    }

    /// The ids Goto's Actions leave out: `weep/goto/git` outside a git
    /// repository.
    pub(super) fn goto_hidden_actions(&self) -> Vec<&'static str> {
        let mut hidden = self.hidden_actions();
        if self.repo.is_none() {
            hidden.push("weep/goto/git");
        }
        if !cfg!(target_os = "linux") {
            hidden.extend(["weep/install-desktop-entry", "weep/uninstall-desktop-entry"]);
        }
        hidden
    }

    /// `weep/goto/git`: Goto's titled list of the branches and commits.
    pub(super) fn goto_git(&mut self, _: &GotoGit, window: &mut Window, cx: &mut Context<Self>) {
        if self.repo.is_none() {
            return;
        }
        self.open_goto(GotoMode::Git, window, cx);
    }

    /// Enter on a run row: as the Run & Debug popup's Run, or its Debug
    /// (Alt+Enter), found again by name in run.json as it is now.
    pub(super) fn goto_run(&mut self, name: &str, debug: bool, cx: &mut Context<Self>) {
        let configs = self.run_configurations_or_notify(cx);
        let Some(ix) = configs.iter().position(|c| c.name == name) else {
            return;
        };
        if debug {
            self.debug_configuration_at(ix, cx);
        } else {
            self.run_configuration_at(ix, cx);
        }
    }

    /// Enter on a branch row: its log in the History tool, its tip
    /// selected; never a checkout (both IDEs, the live pass).
    pub(super) fn goto_branch(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.git_history_jump_to_tool(&GitHistoryJumpToTool, window, cx);
        self.history_tool
            .update(cx, |h, cx| h.reveal_branch(name, cx));
    }

    /// Enter on a commit row: the History tool, on the commit.
    pub(super) fn goto_commit(
        &mut self,
        id: String,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.git_history_jump_to_tool(&GitHistoryJumpToTool, window, cx);
        self.history_tool
            .update(cx, |h, cx| h.reveal_commit(id, index, cx));
    }

    /// Enter on a snapshot row: the Snapshots tool with it selected, and
    /// the snapshot shown, as the tool's own Enter shows it.
    pub(super) fn goto_snapshot(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_to_tool(Tool::Snapshots, window, cx);
        self.history
            .snapshots
            .update(cx, |t, cx| t.select_id(&id, cx));
        self.show_snapshot(id, cx);
    }
}
