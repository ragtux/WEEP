//! Every action WEEP binds, named after the Fleet action it stands in for
//! (see `assets/keymap/default.json` and `keymap.rs` for the mapping).

use gpui::actions;

// The Markdown preview (`toggle-split-preview`) and Fleet's `markdown/*`
// edits, run by the workspace on a Markdown file's editor
// (`workspace/markdown.rs`).
actions!(
    markdown,
    [
        ToggleSplitPreview,
        MarkdownToggleBold,
        MarkdownToggleItalic,
        MarkdownToggleStrikethrough,
        MarkdownCreateCode,
        MarkdownCreateLink
    ]
);

actions!(
    workspace,
    [
        Quit,
        // macOS's application menu: not Fleet actions, so not in the keymap's
        // table; the app answers them itself.
        HideApp,
        HideOtherApps,
        ShowAllApps,
        Save,
        SaveAll,
        CloseTab,
        CloseOtherTabs,
        CloseTabsToTheRight,
        CloseSavedTabs,
        ReopenClosedTab,
        CloseWindow,
        // Linux's caption drawn by WEEP: its close button, answered as the
        // system's close button is.
        CaptionClose,
        NextTab,
        PrevTab,
        SwitchToNextFile,
        SwitchToPreviousFile,
        ToggleLeftPanel,
        ToggleBottomPanel,
        ToggleRightPanel,
        HideAllPanels,
        HideActivePanel,
        FocusEditor,
        NewFile,
        SplitRight,
        SplitDown,
        // WEEP's own (`docs/weep-ids.md`): the active file's tab in a new
        // window, as a torn tab, leaving this one or kept here too.
        MoveTabIntoNewWindow,
        CopyTabIntoNewWindow,
        Unsplit,
        FocusNextSplit,
        FocusPreviousSplit,
        FocusFirstSplit,
        FocusLastSplit,
        FocusLeftSplit,
        FocusRightSplit,
        FocusTopSplit,
        FocusBottomSplit,
        MoveTabToNextSplit,
        MoveTabToPreviousSplit,
        MoveTabToFirstSplit,
        MoveTabToLastSplit,
        MoveTabToLeftSplit,
        MoveTabToRightSplit,
        MoveTabToTopSplit,
        MoveTabToBottomSplit,
        ZoomIn,
        ZoomOut,
        ResetZoom,
        ToggleFullScreen,
        MinimizeWindow,
        EditSettingsFile,
        EditKeymapFile,
        Find,
        Replace,
        ReplaceOne,
        ReplaceAll,
        NextOccurrence,
        PrevOccurrence,
        GotoLine,
        RenameFile,
        OpenInSplit,
        GitCommitJumpToTool,
        GitFileHistory,
        GitHistoryJumpToTool,
        GitToggleBlame,
        GitPush,
        GitPull,
        GitNewBranch,
        GitBranches,
        GitRevert,
        GitShowDiff,
        GitFetch,
        GitPullAndPush,
        GitInit,
        NewDiffTab,
        DiffTwoFiles,
        DiffWithClipboard,
        DeleteFile,
        ChangeLineEndings,
        PasteFromHistory,
        // M3: the Goto panel, the Search tool, the Files tool, popups, windows
        GotoEverything,
        GotoFile,
        GotoSymbol,
        GotoAction,
        GotoTool,
        GotoRecentFile,
        ShowFileSymbols,
        ToggleGotoPreview,
        FindInPath,
        ReplaceInPath,
        SearchJumpToTool,
        FilesJumpToTool,
        NewFolder,
        ToggleHiddenFiles,
        OpenInAssociatedApplication,
        ShowInFileManager,
        CopyPath,
        ShowContextMenu,
        ShowMainMenu,
        OpenSettings,
        ShowRecentWorkspaces,
        // `rename-workspace`: the workspace menu's "Rename Workspace...".
        RenameWorkspace,
        // `open` (Ctrl+O): a path in the prompt (`open_path.rs`).
        OpenPath,
        ToggleNotifications,
        ClearNotifications,
        // WEEP's own (`docs/weep-ids.md`): the toolbar's lightning and the
        // workspace's name by keys, a panel's tool tabs.
        ShowSmartMode,
        ShowWorkspaceMenu,
        NextToolTab,
        PrevToolTab,
        CloseToolTab,
        // Linux: the desktop entry and icon (`desktop_entry.rs`).
        InstallDesktopEntry,
        UninstallDesktopEntry,
        MakeSnapshot,
        CloseAllTabs,
        CopyRelativePath,
        About,
        // M5: the Terminal tool
        TerminalNewTool,
        TerminalToggle,
        TerminalJumpToTool,
        TerminalNewWithProfile,
        TerminalSelectDefaultProfile,
        TerminalEditProfiles,
        // M6: run configurations and problems
        RunAndDebug,
        RunInContext,
        Rerun,
        StopRunConfigurations,
        RunStop,
        RunEditConfigurations,
        RunDeleteConfiguration,
        // M7: Smart Mode through a language server. These need an editor
        // focused (the keymap binds them in the Editor context) and run in
        // the workspace, which owns the servers.
        Completion,
        SmartCompletion,
        ShowParameterInfo,
        ShowDocumentation,
        GoToDeclaration,
        GoToTypeDeclaration,
        FindUsages,
        RenameSymbol,
        QuickFixes,
        ApplyPrimaryQuickFix,
        // M10: the quick fixes popup's preview (Ctrl+P while it is open).
        ShowQuickFixesPreview,
        ReformatCode,
        OptimizeImports,
        Back,
        Forward,
    ]
);

// The actions a focused terminal answers (`Terminal` key context).
actions!(
    terminal,
    [
        TerminalClear,
        TerminalCopy,
        TerminalPaste,
        SelectAllTerminal
    ]
);

actions!(
    editor,
    [
        MoveUp,
        MoveDown,
        MoveLeft,
        MoveRight,
        SelectUp,
        SelectDown,
        SelectLeft,
        SelectRight,
        Home,
        End,
        SelectHome,
        SelectEnd,
        PageUp,
        PageDown,
        SelectPageUp,
        SelectPageDown,
        DocStart,
        DocEnd,
        SelectDocStart,
        SelectDocEnd,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        Backspace,
        Delete,
        DeleteWordBackward,
        DeleteWordForward,
        DeleteToLineStart,
        DeleteToLineEnd,
        NextSymbol,
        PreviousSymbol,
        DeleteLine,
        DuplicateLine,
        MoveLineUp,
        MoveLineDown,
        Newline,
        NewlineBelow,
        NewlineAbove,
        Tab,
        Outdent,
        Undo,
        Redo,
        Copy,
        Cut,
        Paste,
        SelectAll,
        CommentLine,
        CommentBlock,
        JoinLines,
        CompleteStatement,
        Cancel,
        AddCaretAbove,
        AddCaretBelow,
        AddCaretsToLineEnds,
        SelectNextOccurrence,
        SelectAllOccurrences,
        UnselectOccurrence,
        ExpandSelection,
        ShrinkSelection,
        MoveToMatchingBracket,
        ExpandFolding,
        CollapseFolding,
        ToggleCase,
        GoToNextProblem,
        GoToPreviousProblem,
    ]
);

actions!(
    files,
    [
        TreeUp,
        TreeDown,
        TreeLeft,
        TreeRight,
        TreeOpen,
        TreeSelect,
        TreeExtendUp,
        TreeExtendDown,
        TreeHome,
        TreeEnd,
        TreePageUp,
        TreePageDown,
        TreeEscape,
        NextCompactFolder,
        PreviousCompactFolder
    ]
);

actions!(
    popup,
    [
        PopupUp,
        PopupDown,
        PopupConfirm,
        PopupCancel,
        PopupBackspace,
        /// Ctrl+Tab's "Switch Files": close the selected row's file.
        PopupDelete,
        PopupLeft,
        PopupRight,
        PopupTab,
        PopupBackTab,
        PopupPageUp,
        PopupPageDown
    ]
);

// M8: the debugger through a debug adapter (DAP). Declared together so the
// views that answer them (the editor, the Debug, Breakpoints and Debugger
// Console tools, the floating debug panel) and the keymap's table
// (`keymap.rs`, Fleet's ids) share one set.
actions!(
    debug,
    [
        DebugInContext,
        DebugResume,
        DebugPause,
        DebugStepOver,
        DebugStepInto,
        DebugForceStepInto,
        DebugStepOut,
        DebugStop,
        DebugToggleBreakpoint,
        DebugToggleEnabledBreakpoint,
        DebugRemoveBreakpoint,
        DebugAddWatch,
        DebugEditWatch,
        DebugDeleteWatch,
        DebugDropFrame,
        DebugQuickEvaluateExpression,
        DebugJumpToTool,
        DebugNewTool,
        DebugBreakpointsJumpToTool,
        NewBreakpointsTool,
        DebugConsoleJumpToTool,
        DebugConsoleNewTool,
        DebuggerAttachToProcess,
        // M8 (batch 13): Fleet's Restart (Processes row, floating panel),
        // whose id is unknown: dispatched by those buttons, not in the
        // keymap's table.
        DebugRestart,
        // The Run & Debug popup's Alt+Enter (batch 13: "Debug ⌥↩"), bound
        // by `run_popup::bind_keys` in its own context.
        RunPopupDebug
    ]
);

// M9: the Rust tools (`docs/rust-tools.md`). Fleet has none of these but
// `run/test/show-comparison-failure`, so the others' ids are WEEP's own
// under `weep/` (`keymap.rs`), with no chord in the bundled keymap. Each
// lane answers its own in its `workspace/` file; the three that read the
// caret run on the focused editor (the keymap's Editor context).
actions!(
    rust,
    [
        // M10, snippets: `insert-snippet` (expand the prefix at the caret),
        // WEEP's own `weep/insert-live-template` (the workspace's list) and
        // Fleet's `editor/*-placeholder` ids, which move through a session.
        InsertSnippet,
        InsertLiveTemplate,
        // M12 (lane 8): WEEP's own `weep/goto/git`, Goto's branches and commits.
        GotoGit,
        NextPlaceholder,
        PreviousPlaceholder,
        DropPlaceholder,
        // The tests lane (`workspace/tests.rs`).
        TestsJumpToTool,
        TestsRerunFailed,
        TestShowComparisonFailure,
        // The lsp lane (`workspace/smart/{hierarchy,flycheck,marks}.rs`).
        CallHierarchy,
        CallHierarchyJumpToTool,
        ExpandMacro,
        GoToImplementations,
        // M12: the type hierarchy in the Hierarchy tool, Fleet's
        // `go-to-super`.
        TypeHierarchy,
        GoToSuper,
        LinterRun,
        LinterCancel,
        LinterUseCheck,
        LinterUseClippy,
        // The dap lane (`workspace/debug_tools.rs`).
        DebugMemoryJumpToTool,
        DebugDisassemblyJumpToTool,
        DebugParallelStacksJumpToTool,
        DebugAddDataBreakpoint,
        DebugShowInMemory,
        // The cargo lane (`workspace/cargo.rs`).
        CargoJumpToTool,
        CargoRefresh,
        CoverageJumpToTool,
        CoverageRun,
        CoverageClear,
        RunApplyFix,
    ]
);

// The frame rate counter (`frame_meter.rs`), WEEP's own: Fleet has none.
actions!(frame_meter, [ToggleFrameRate]);

// M12: the TODO tool (`workspace/todo.rs`), WEEP's own: Fleet has none.
actions!(todo, [TodoJumpToTool, TodoRefresh]);

// M10: Fleet's `select-toolchain`("Show a selector for the toolchain in the
// current context"), answered in `workspace/toolchains.rs`.
actions!(toolchain, [SelectToolchain]);

// M10, the history lane (`workspace/snapshots.rs`): Fleet's ids for its
// Snapshots tool (`fleet.plugins.localHistory.frontend`'s
// documentation.yaml) and its devkit Gallery tool (`fleet.plugins.devkit`),
// where WEEP shows the `banner.*` bands (`banner.rs`).
actions!(
    history,
    [
        SnapshotsJumpToTool,
        NewSnapshotsTool,
        GalleryJumpToTool,
        NewGalleryTool,
    ]
);

// M12, the structure lane (`workspace/structure.rs`): Fleet's ids for its
// Symbols in File tool (`documentation.yaml`).
actions!(
    symbols_tree,
    [
        SymbolsTreeJumpToTool,
        NewSymbolsTreeTool,
        // WEEP's own: the IDEs' Structure switches Fleet's tool lacks.
        SymbolsTreeSortAlphabetically,
        SymbolsTreeFollowCaret,
    ]
);

// M12, the Problems tool (`workspace/problems.rs`): WEEP's own id, Fleet
// has no workspace Problems tool.
actions!(problems, [ProblemsJumpToTool]);

// M10, the search-forms lane: Fleet's `go-to-prev-history-item` and
// `go-to-next-history-item` (Alt+Up, Alt+Down), the Search tool's query
// history its placeholder names ("Search (Alt+Up for history)").
actions!(search, [GoToPrevHistoryItem, GoToNextHistoryItem]);

// The databases pack, step 6 (`data_grid.rs`, `workspace/tables.rs`): the
// data grid's own actions under `weep/grid/` (answered by the focused
// grid; default chords in `data_grid::bind_keys_once`) and a CSV file's
// table under `weep/csv/` (answered by the workspace). Fleet has no grid.
actions!(
    grid,
    [
        GridCopy,
        GridSelectAll,
        GridSelectRow,
        GridSelectColumn,
        GridSort,
        GridExportCsv,
        GridNextPage,
        GridPreviousPage,
        GridFirstPage,
        GridLastPage,
        // Step 7, the grid's editing.
        GridEditCell,
        GridSetNull,
        GridSetDefault,
        GridAddRow,
        GridDeleteRows,
        GridRevert,
        GridRevertAll,
        GridSubmit,
        GridPreview,
        CsvToggleTable,
        CsvToggleHeader,
    ]
);

// The databases pack, step 4 (`workspace/databases.rs`): WEEP's own ids
// under `weep/database/` (Fleet has no database tool). The six after the
// first act on the Database tool's selected row.
actions!(
    database,
    [
        DatabaseJumpToTool,
        DatabaseConnect,
        DatabaseDisconnect,
        DatabaseRefresh,
        DatabaseCancel,
        DatabaseTestConnection,
        DatabaseCopyName,
        DatabaseCopyQualifiedName,
        DatabaseOpenConnections,
        // Step 5, the SQL console (`workspace/console.rs`).
        DatabaseRun,
        DatabaseRunFile,
        DatabaseAttach,
        DatabaseCommit,
        DatabaseRollback,
        DatabaseToggleTransactionMode,
        QueryOutputJumpToTool,
        // The Query Output tool's own: the selected log entry.
        QueryOutputCopy,
    ]
);

// M12, the locations lane: WEEP's own `weep/recent-locations` and
// `weep/recent-changed-locations` (`workspace/recent_locations.rs`).
actions!(locations, [RecentLocations, RecentChangedLocations]);

// M12, the Bookmarks lane (`bookmarks.rs`, `workspace/bookmarks.rs`): Fleet
// has no bookmarks, so the ids are WEEP's own (`weep/toggle-bookmark`,
// `weep/next-bookmark`, `weep/previous-bookmark`,
// `weep/bookmarks/jump-to-tool`).
actions!(
    bookmarks,
    [
        ToggleBookmark,
        NextBookmark,
        PreviousBookmark,
        BookmarksJumpToTool,
    ]
);
