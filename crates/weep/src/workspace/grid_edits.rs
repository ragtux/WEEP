//! A result's grid edits (the databases pack, step 7; `docs/roadmap.md`).
//! The grid (`data_grid.rs`) keeps the pending changes and turns them into
//! statements (`weep_db::edit`); this is the workspace's side:
//!
//! - what each result tab's grid edits: the console hands over the
//!   connection and the statement with each result
//!   ([`Workspace::grid_source`]), and the table is found in the
//!   connection's catalog, again whenever the catalog is read again (a
//!   result shown before the catalog was read becomes editable then);
//! - Submit: the statements go to the store (`DatabaseStore::apply`), which
//!   runs them in one transaction on the connection's worker; the answer
//!   goes back to the grid and into the output log. A connection that is
//!   not open is connected, and the changes stay pending until Submit is
//!   pressed again;
//! - the questions: a tab's cross, another page, or closing the window
//!   while changes are pending ask first in Fleet's confirm dialog. A next
//!   result does not ask: it opens another tab, the one with changes being
//!   kept as a pinned one is (`query_output.rs`). A disconnect does not ask
//!   either: the changes are statements by key, and stay pending for the
//!   next connect.

use super::*;
use crate::data_grid::{DataGrid, GridEvent, PageRequest};
use crate::database_store::{AppliedEvent, ConnectionId, RequestId, StoreEvent};
use crate::query_output::{EditSource, LogEntry, PendingEvent};
use std::sync::Arc;
use std::time::SystemTime;
use weep_db::edit::{self, Statement};
use weep_db::ResultSet;

/// The words of the question asked before pending changes are dropped.
pub fn discard_question(count: usize) -> String {
    match count {
        1 => "Discard 1 pending change?".to_string(),
        n => format!("Discard {n} pending changes?"),
    }
}

impl Workspace {
    pub(super) fn init_grid_edits(&mut self, cx: &mut Context<Self>) {
        let store = self.databases.store.clone();
        cx.subscribe(&store, |this, _, event: &AppliedEvent, cx| {
            this.grid_applied(event, cx)
        })
        .detach();
        cx.subscribe(&store, |this, _, event: &StoreEvent, cx| match event {
            // A submit whose connection went first.
            StoreEvent::Ran {
                request,
                result: Err(error),
                ..
            } => this.grid_submit_lost(*request, error.to_string(), cx),
            StoreEvent::Connection(id) => this.grid_targets_again(id, cx),
            _ => {}
        })
        .detach();
        let output = self.console.output.clone();
        cx.subscribe(&output, |this, _, event: &PendingEvent, cx| match event {
            PendingEvent::AskClose { tab, count } => this.ask_close_grid(*tab, *count, cx),
        })
        .detach();
    }

    /// A result shown in `grid`, from `sql` run on `connection`: what the
    /// grid edits.
    pub(super) fn grid_source(
        &mut self,
        grid: &Entity<DataGrid>,
        connection: &ConnectionId,
        sql: &str,
        cx: &mut Context<Self>,
    ) {
        let output = self.console.output.clone();
        let id = grid.entity_id();
        if !output.read(cx).sources.contains_key(&id) {
            cx.subscribe(grid, |this, grid, event: &GridEvent, cx| match event {
                GridEvent::Submit(statements) => this.grid_submit(&grid, statements, cx),
                GridEvent::DiscardFor(request) => this.ask_discard_page(&grid, *request, cx),
                _ => {}
            })
            .detach();
        }
        let source = EditSource {
            connection: connection.clone(),
            sql: sql.to_string(),
            catalog: 0,
        };
        output.update(cx, |o, _| o.sources.insert(id, source));
        self.grid_target(grid, cx);
    }

    /// Finds what the grid's result is in the connection's catalog.
    fn grid_target(&mut self, grid: &Entity<DataGrid>, cx: &mut Context<Self>) {
        let output = self.console.output.clone();
        let id = grid.entity_id();
        let Some(source) = output.read(cx).sources.get(&id).cloned() else {
            return;
        };
        let Some(info) = self.databases.store.read(cx).info(&source.connection) else {
            return;
        };
        let catalog = info.catalog.clone();
        let address = catalog.as_ref().map_or(0, |c| Arc::as_ptr(c) as usize);
        let result = ResultSet {
            columns: grid.read(cx).grid().columns().to_vec(),
            ..ResultSet::default()
        };
        let target = edit::target(&info.driver, &source.sql, &result, catalog.as_deref());
        grid.update(cx, |g, cx| g.set_target(target, cx));
        output.update(cx, |o, _| {
            if let Some(source) = o.sources.get_mut(&id) {
                source.catalog = address;
            }
        });
    }

    /// The connection's catalog was read again: its grids find their
    /// tables in it again.
    fn grid_targets_again(&mut self, connection: &ConnectionId, cx: &mut Context<Self>) {
        let address = self
            .databases
            .store
            .read(cx)
            .info(connection)
            .and_then(|info| info.catalog)
            .map_or(0, |c| Arc::as_ptr(&c) as usize);
        let output = self.console.output.read(cx);
        let grids: Vec<Entity<DataGrid>> = output
            .sources
            .iter()
            .filter(|(_, s)| &s.connection == connection && s.catalog != address)
            .filter_map(|(id, _)| output.grid_of(*id))
            .collect();
        for grid in grids {
            self.grid_target(&grid, cx);
        }
    }

    fn grid_submit(
        &mut self,
        grid: &Entity<DataGrid>,
        statements: &[Statement],
        cx: &mut Context<Self>,
    ) {
        let output = self.console.output.clone();
        let id = grid.entity_id();
        let Some(source) = output.read(cx).sources.get(&id).cloned() else {
            grid.update(cx, |g, cx| {
                g.not_submitted("This result has no connection", cx)
            });
            return;
        };
        let sql: Vec<String> = statements.iter().map(|s| s.sql.clone()).collect();
        let store = self.databases.store.clone();
        let request = store.update(cx, |store, cx| store.apply(&source.connection, sql, cx));
        match request {
            Some(request) => {
                output.update(cx, |o, _| o.submits.insert(request, id));
            }
            None => {
                store.update(cx, |store, cx| store.connect(&source.connection, cx));
                grid.update(cx, |g, cx| {
                    g.not_submitted(
                        "The connection is closed: it is being opened. Submit again once it is",
                        cx,
                    )
                });
            }
        }
    }

    fn grid_applied(&mut self, event: &AppliedEvent, cx: &mut Context<Self>) {
        let output = self.console.output.clone();
        let Some(id) = output.update(cx, |o, _| o.submits.remove(&event.request)) else {
            return;
        };
        let Some(grid) = output.read(cx).grid_of(id) else {
            return;
        };
        let statements = grid.read(cx).submitting_statements();
        let (line, failed) = match &event.result {
            Ok(applied) => (
                crate::data_grid::submit_words(applied.rows.len(), applied.committed),
                false,
            ),
            Err(failure) => (crate::data_grid::failure_words(failure, &statements), true),
        };
        grid.update(cx, |g, cx| g.applied(event.result.clone(), cx));
        let name = self
            .databases
            .store
            .read(cx)
            .info(&event.connection)
            .map(|info| info.name)
            .unwrap_or_default();
        let line = format!("{line} in {}", weep_db::log::duration(event.took));
        self.grid_log(name, &statements, line, failed, cx);
    }

    /// A submit's entry in the output log: the statements, how it ended.
    fn grid_log(
        &mut self,
        name: String,
        statements: &[Statement],
        line: String,
        failed: bool,
        cx: &mut Context<Self>,
    ) {
        let now = SystemTime::now();
        let secs = now
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let offset = i64::from(weep_history::local_offset(secs));
        let mut lines: Vec<String> = statements.iter().map(|s| format!("{};", s.sql)).collect();
        lines.push(line);
        let entry = LogEntry {
            time: weep_db::log::clock(now, offset),
            heading: Some(format!("{name}> submit")),
            lines,
            notices: Vec::new(),
            failed,
            target: None,
        };
        self.console.output.update(cx, |o, cx| o.push(entry, cx));
    }

    fn grid_submit_lost(&mut self, request: RequestId, words: String, cx: &mut Context<Self>) {
        let output = self.console.output.clone();
        let Some(id) = output.update(cx, |o, _| o.submits.remove(&request)) else {
            return;
        };
        if let Some(grid) = output.read(cx).grid_of(id) {
            let words = format!("Not submitted: {words}. The changes are still pending");
            grid.update(cx, |g, cx| g.not_submitted(words, cx));
        }
    }

    /// A tab's cross while its grid holds pending changes.
    fn ask_close_grid(&mut self, tab: usize, count: usize, cx: &mut Context<Self>) {
        let output = self.console.output.clone();
        self.confirm(
            discard_question(count),
            Some("Closing the tab drops them: nothing was written to the database.".into()),
            vec![
                DialogButton::dangerous("Discard and Close"),
                DialogButton::secondary("Cancel"),
            ],
            cx,
            move |_, choice, cx| {
                if choice == 0 {
                    output.update(cx, |o, cx| o.close_tab_now(tab, cx));
                }
            },
        );
    }

    /// Another page while changes are pending.
    fn ask_discard_page(
        &mut self,
        grid: &Entity<DataGrid>,
        request: PageRequest,
        cx: &mut Context<Self>,
    ) {
        let count = grid.read(cx).pending();
        let grid = grid.clone();
        self.confirm(
            discard_question(count),
            Some("Another page drops them: submit first to keep them.".into()),
            vec![
                DialogButton::dangerous("Discard and Go On"),
                DialogButton::secondary("Cancel"),
            ],
            cx,
            move |_, choice, cx| {
                if choice == 0 {
                    grid.update(cx, |g, cx| g.discard_and_page(request, cx));
                }
            },
        );
    }

    /// Whether closing the window must ask about pending changes first.
    pub(super) fn grid_edits_hold(&self, cx: &App) -> bool {
        let output = self.console.output.read(cx);
        !output.close_confirmed && !output.pending_tabs().is_empty()
    }

    /// Asks whether to close with pending changes (they are dropped); `then`
    /// runs on yes. False where there is nothing to ask.
    pub(super) fn ask_about_grid_edits(
        &mut self,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Workspace, &mut Context<Workspace>) + 'static,
    ) -> bool {
        if !self.grid_edits_hold(cx) {
            return false;
        }
        let tabs = self.console.output.read(cx).pending_tabs();
        let count: usize = tabs.iter().map(|(_, n)| n).sum();
        let names: Vec<String> = tabs.into_iter().map(|(title, _)| title).collect();
        self.confirm(
            discard_question(count),
            Some(
                format!(
                    "{}: closing drops them, nothing was written.",
                    names.join(", ")
                )
                .into(),
            ),
            vec![
                DialogButton::dangerous("Discard and Close"),
                DialogButton::secondary("Cancel"),
            ],
            cx,
            move |this, choice, cx| {
                if choice == 0 {
                    this.console
                        .output
                        .update(cx, |o, _| o.close_confirmed = true);
                    let entity = cx.entity();
                    cx.defer(move |cx| entity.update(cx, |this, cx| then(this, cx)));
                }
            },
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_counts_the_changes() {
        assert_eq!(discard_question(1), "Discard 1 pending change?");
        assert_eq!(discard_question(3), "Discard 3 pending changes?");
    }
}
