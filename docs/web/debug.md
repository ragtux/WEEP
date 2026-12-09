# The web pack, lane `debug`: Node and the browsers under vscode-js-debug

Step 6 of the pack (`docs/roadmap.md`, "The packs", entry 3): debugging Node and Chrome
through vscode-js-debug over DAP, with a session per child process in `weep-dap` (the owner's
decision 4 of the WebStorm probe's synthesis). Built 2026-12-08 against js-debug 1.117.0
(nixpkgs' `vscode-js-debug`), Node 24.22.3 and Chromium 158 on Linux.

The probe had checked js-debug only against its option list. This lane is the first to run
it, so what the adapter does is written down here as it was seen ("What js-debug does",
below); where that differs from the probe's reports, the adapter wins.

## What was built, and where

| File | What it owns |
|---|---|
| `crates/weep-dap/src/server.rs` | An adapter that is a server: started with the address to listen on, a connection per session. A Unix socket in a folder only the user can enter (under `/tmp` when the usual folders' paths are too long; TCP on 127.0.0.1 only on Windows or with `WEEP_DAP_TCP`); its process group, killed whole on drop; the watchdog that kills the group when WEEP is gone |
| `crates/weep-dap/src/tree.rs` | `Client`: one debug session as its owner sees it, over every session the adapter asks for with `startDebugging`. Ids (with aliases for a child's ids that do not fit), joins, breakpoints for every session, stops one at a time, the end. `Client::prepare` (what waits, off the owner's thread) and `Client::open` |
| `crates/weep-dap/src/client.rs` | `Connection` (the former `Client`): one session on one link, the adapter's own process or a server's connection. `startDebugging` is handed to the tree; `Start::Configured` sends an adapter's own arguments |
| `crates/weep-dap/src/js.rs` | js-debug's `launch` and `attach` for Node and Chrome/Edge as `Start`s, "debug this command line under Node", where a browser is, the `node` stand-in |
| `crates/weep-dap/src/adapters.rs` | `js-debug` beside `lldb-dap`: found on `PATH` or in WEEP's `adapters` folder, the words for a missing one, `attach_to` (which running processes are an adapter's own) |
| `crates/weep-dap/src/install.rs` | The pinned release archive: download on the user's click, size and SHA-256 checked, unpacked beside its final folder (a name of its own, one unpack at a time in the process) and moved into place |
| `crates/weep-dap/tests/js.rs` | The client against the real js-debug (14 tests, below) |
| `crates/weep-lang/src/table.rs` | `adapter: Some("js-debug")` on the four web rows; the run types `node`, `nodeAttach`, `browser` on JavaScript's row |
| `crates/weep/src/js_debug.rs` | A run.json row of the three types as js-debug's start, by Fleet's field names; the browser's profile folder; `debug_command` for the other lanes' rows |
| `crates/weep/src/pack.rs` | `debug_start` (the adapter's module by its name), `adapters_dir`, `adapter_to_install`, `attach_start`, the rung `NativeDebug` |
| `crates/weep/src/workspace/debug.rs` | A row its adapter's module reads is started without a command; the missing adapter's notification with its install link; the attach dialog's choice handed to the language's adapter when the process is its own |
| `crates/weep/src/debugger.rs` | An end without an exit code is a failure only when a code was due or the user stopped; the console's first lines for an adapter of its own; the adapter started off the main thread (`DebugSession::start` then `opened`), the session reading "Starting…" meanwhile |
| `crates/weep/src/breakpoints_tool.rs`, `workspace/workbench.rs`, `workspace.rs` | The Rust panic's exception breakpoint is listed only where native programs are debugged |

`weep-dap` gained four dependencies, all in the tree already through gpui or `weep-crates`:
`ureq`, `sha2`, `flate2`, `tar` (the install), and `libc` on Unix (the process group's kill).

## Decisions

### One session, its processes as threads

The question was how the user sees a session tree. Fleet's Debug tool draws one session with a
thread list, a frames list and variables; M9's Parallel Stacks merges every thread's stack.
Nothing in those forms knows of sessions, and nothing had to learn:

- **The tree is inside `weep-dap`.** The app still owns one `weep_dap::Client` per debug run
  and sees one session. A child session's threads, frames, variable references and request
  ids are the owner's with the session's number above bit 40; the first session's are
  untouched, so lldb-dap's single session is exactly what it was (its 19 tests pass
  unchanged). A child's id that does not fit below bit 39 (one at or above 2^39, or
  negative) gets an alias from 2^39 up in a table of the tree's, still under the session's
  number, so it reaches its own session; the Debug tool then shows the alias as the
  thread's number. js-debug 1.117's ids are small counters: the table stays empty with it.
  The first session's ids are not aliased (lldb-dap's are 32-bit).
- **A process is a thread of the one session.** js-debug gives each Node process one thread
  named `<script> [<pid>]`, so the thread list reads as the process list, and Parallel Stacks
  shows every process's stack. No new drawing, in either skin.
- **`threads` and every-stack requests ask every session and answer once**; a request with a
  thread, frame or variable goes to the session its id names; one with nothing to route by (an
  evaluation while running, a memory read) goes to the session last stopped, else the newest.
- **Breakpoints go to every session**, and to each child as it starts, before its
  `configurationDone` (line breakpoints, function breakpoints, exception filters). The owner
  sees one id per breakpoint, the tree's own, whatever each session calls it; a breakpoint is
  verified once any session verified it. (js-debug's first session answers every breakpoint
  "unverified"; the child that loads the script verifies it with a `breakpoint` event.)
  Each session's map of its breakpoint ids is the list it last answered: while a file's new
  list is on its way, a stop still names the breakpoint of the list before, which the owner
  still knows. Only the answer to the last `setBreakpoints` sent for a file (matched by its
  request id, the ones a connection sends as it starts included) is taken as that list's
  verdicts; an older one arriving late is dropped, and a session still to answer has no say
  in the merged verdict.
- **Stops are shown one at a time.** A stop names its thread; `allThreadsStopped` is believed
  only while one session lives. A second process stopping takes the view, as a second stop
  always did. When the session shown runs on (resume, a step, its end) and another is still
  stopped, that stop is reported again, so nothing stays stopped unseen. This is the one
  place a user could be surprised: after Resume the tool may show another process's stop at
  once. The alternative, a session switcher in the Debug tool, is a form Fleet does not have.
- **A child ending takes its threads away and nothing else.** The first session's end is the
  session's. Stop is the first session's `terminate` or `disconnect`, which the adapter
  carries to its children.
- **Built as the protocol's feature**: `supportsStartDebuggingRequest` is declared to every
  adapter. One on its pipes that asks for a child is told it has one session.

### A server adapter

js-debug's `dapDebugServer.js` takes `[port|socket path] [host]` and prints `Debug server
listening at <address>`. WEEP gives it a **Unix socket** in a fresh folder with mode 0700 under
`XDG_RUNTIME_DIR` (else the temporary folder): a TCP port on localhost can be connected to by
any local user, and a debug adapter runs code. Where that path would not fit a socket's name
(a long `XDG_RUNTIME_DIR` or `TMPDIR`), the folder is made under `/tmp` instead, the same way
(mode 0700, a `create` that fails on a folder already there, as `mkdtemp`). Only where there
are no Unix sockets (Windows) does it ask for port 0 on 127.0.0.1 and read the port from the
announcement. `WEEP_DAP_TCP` in the environment forces TCP (a way out, not a setting).

**On Windows the server is a TCP port any local user can connect to** while a session runs:
left, not closed. What would close it: js-debug's `dapDebugServer.js` takes any non-numeric
first argument as a path for Node's `net.Server.listen({path})` (read in 1.117.0's
`dapDebugServer.js`), which on Windows is a named pipe (`\\.\pipe\<name>`), and it announces
the pipe's name. The client would then need a named-pipe connection with overlapped I/O (a
synchronous pipe handle serialises the reader thread's `ReadFile` and the writer's
`WriteFile`, so a blocked read stops every write) through `windows-sys`, and a pipe name no
other user can guess or claim first. None of it can be built or checked on this Linux
machine (no Windows target installed), so none was written.

**Leftovers.** The server and all it starts run in a process group of their own
(`process_group(0)`), killed with SIGKILL when the `Client` is dropped. For WEEP itself being
killed there is a watchdog: a `/bin/sh` in a group of its own that reads a pipe only WEEP
holds and kills the server's group when the pipe ends. Tested: stop, drop, and SIGKILL of the
owning process each leave no node and no server (`tests/js.rs`). **Windows has neither** (no
process groups in the standard library): there the server is terminated on drop and its
debuggees are left to js-debug. Left, not built: what would close it is a Job Object with
`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, the server assigned to it right after its spawn
(`windows-sys` 0.52, 0.59 and 0.61 are already in `Cargo.lock`, so no new crate), the job's
handle held by the `Server` and closed on drop; the kernel then ends the job when WEEP ends
however it ends, which also stands for the watchdog. It cannot be compiled here (`cargo check
--target x86_64-pc-windows-gnu` needs the Windows standard library, which this machine does
not have and which would have to be downloaded), so it was not written.

### Installing the adapter

A missing js-debug is a notification with what was looked for and a link, "Install into WEEP's
folder" (the servers' words). On the click only, `weep_dap::install` fetches
`js-debug-dap-v1.117.0.tar.gz` from the project's GitHub release, checks its size (1 216 795
bytes) and SHA-256 (`ad8d04ed…0772`, of the archive as downloaded on 2026-12-08) and unpacks it
into `adapters/js-debug/1.117.0/` in WEEP's config folder, moved into place only when whole.
WEEP then runs `node <folder>/js-debug/src/dapDebugServer.js`, on the node of the
debuggee's folder (the workspace's Node.js toolchain, its `bin` first on `PATH`); the
release counts as found by its entry file alone, since the lookup is made outside any
workspace and would see only `PATH`'s node. A start with no node anywhere fails with the
spawn's error and "js-debug runs on Node.js: install it, or choose a Node.js toolchain".

Two installs at once (two windows' links) both end installed: the unpack holds a lock of
the process's, finds the release installed when the other got there first, and unpacks into
a partial folder named by the process, a count and the clock. Partial folders of the
version older than ten minutes (an unpack cut short by a crash) are removed first; a younger
one may be another WEEP's unpack under way and is left.

- **What is sent, where:** one HTTPS GET to `github.com` (redirected to GitHub's release
  storage) with the user agent `weep/<version>`. Nothing else, and never without the click.
- **Never updated.** The version is pinned in the source; a newer adapter is a newer WEEP.
- Lookup order: `js-debug` on `PATH` (nixpkgs' `vscode-js-debug`), then WEEP's folder.
- A browser is **found, never downloaded**, the user's own choice first: the row's
  `browserExecutablePath`; else `PATH` in its own order, each folder asked for
  `google-chrome-stable`, `google-chrome`, `chromium`, `chromium-browser`, `chrome` in turn,
  so a Chromium in a folder before Chrome's is the one started; else macOS's and Windows's
  usual places (Edge the same way). Decided in the closing pass' fixes (2026-12-09): WebStorm
  starts the browser its settings name ("First listed" or a custom path, the probe's
  `02-run-tools.md`, 5.4), Fleet the one its row names; neither puts an installed Chrome over
  a choice, and `PATH`'s order is the user's. Before, each name was looked for through the
  whole `PATH`, so a Chrome late on `PATH` beat a Chromium early on it. js-debug's own lookup
  is never asked: the program found goes as `runtimeExecutable`.

This is a second kind of install beside "a package manager installs a package": the merger
should say so where rule 4 is recorded.

### The run.json types

Fleet's field names, every one listed in Fleet 1.48.261's `documentation.yaml`
(`runConfigurations`, `tools/fleet-probe/out/documentation.yaml.md`). The lane also named "the task
classes of its JavaScript plugin" as a source; class files are never opened (review A1,
2026-12-08), so that source is withdrawn: no field below depends on it. The types of the fields
(`nodeOptions` and the others as lists) are not in the documentation and are an estimate; WEEP
reads a list or a string.

| type | Fleet's fields | to js-debug |
|---|---|---|
| `node` | `file`, `nodeOptions`, `appOptions`, `nodeExecutablePath` | `pwa-node` launch: `program`, `runtimeArgs`, `args`, `runtimeExecutable` |
| `nodeAttach` | `pid`, `kind` (`node`) | `node -e <the attach check>` run first (below), then `pwa-node` attach to 127.0.0.1:9229 |
| `browser` | `url`, `commandLineOptions`, `browserKind` (`chrome`), `browserExecutablePath` | `pwa-chrome` launch: `url`, `runtimeArgs`, `runtimeExecutable` |

with `workingDir`, `environment` and `environmentFile` as on every row. `nodeOptions`,
`appOptions` and `commandLineOptions` are taken as lists of strings (an estimate); one string is
split at spaces. Always sent: `__workspaceFolder` (below), `sourceMaps: true`, `outputCapture: "std"` (the process's own stdout and
stderr, not only the console API), `autoAttachChildProcesses: true`, `console:
"internalConsole"`, `cleanUp: "wholeBrowser"`.

WEEP's own, where Fleet has no field (keys under `weep.`, as settings are):

| key | on | meaning |
|---|---|---|
| `weep.port`, `weep.host` | `nodeAttach` | attach to an inspector port (`node --inspect`) instead of a process id; host `127.0.0.1` unless said |
| `weep.port`, `weep.host` | `browser` | attach to a browser started with `--remote-debugging-port`; `url` then filters the page |
| `weep.webRoot` | `browser` | the folder the page's files are served from; the row's folder unless said |
| `browserKind: "edge"` | `browser` | Fleet says "Currently only 'chrome' is supported"; `edge` is js-debug's `pwa-msedge` |

**The browser's profile** is `browser-profiles/<kind>` in WEEP's config folder: never the
user's own profile (Chrome 136 and later refuse remote debugging on it), kept between
sessions.

**Debugging a command line under Node** (`weep_dap::js::command_under_node`,
`crate::js_debug::debug_command`): the command is js-debug's `runtimeExecutable` with its
arguments and no `program`; js-debug puts its bootloader into `NODE_OPTIONS`, so every Node
process the command starts gets a session. Tested with `npm run start`. This is what the
`npm` and the test rows' Debug will call.

**Attaching by process id.** js-debug's `processId` is resolved by VS Code, not by the DAP
server (given one, the server connects to port 9229 and finds nothing: seen). So WEEP does
what VS Code does: Node's own `process._debugProcess(pid)` turns the inspector on (SIGUSR1 on
Unix), run by `node` before the session starts (`Configuration::before`), then the port is
attached to. The port is Node's fixed default, so one process at a time, and a process started
with `--inspect-port` needs a `weep.port` row.

Since the port is fixed, the process that answers on it is checked first
(`js::ATTACH_CHECK`, a script `node -e` runs as the `before` command). It asks whoever
listens on 127.0.0.1:9229 (that address only) for its process id through the inspector's
own protocol: `/json/list`, then `Runtime.evaluate` of `process.pid` on the listed
WebSocket (Node's own `WebSocket` client, Node 22 and later). The asked process already
listening is attached to as it is; another process listening is refused ("port 9229 is
taken by process <a>, not <b>") before anything is signalled; nobody listening, the
inspector is turned on, waited for (5 s) and asked the same, and a different answer is
refused. A Node older than 22 cannot ask: it goes on when the port was free before the
signal. Tested: the attach, a second attach to the same process (its inspector already
open), and the refusal with the port held by another Node process
(`attaching_by_id_refuses_a_port_another_process_holds`).

**Source maps.** js-debug's defaults (`outFiles`, `resolveSourceMapLocations`, `rootPath`)
say `${workspaceFolder}`, which VS Code fills in through the adapter's internal
`__workspaceFolder` argument. Without it a breakpoint in a compiled file's source never bound
(seen; spelling out `outFiles` and `rootPath` did not help), with it the defaults work. WEEP
sends the workspace's root (the web root for a browser). It is an internal name: the first
thing to check when a js-debug bump breaks `compiled_typescript_stops_in_its_source_through_the_map`.

### Starting off the main thread

What waits in a start runs on gpui's background executor: the configuration's `before`
command (the attach check above), the server's start and its announcement (up to 20 s), the
first connection (`weep_dap::Client::prepare`, whose `Prepared` is `Send`). The session is
"Starting…" in the Debug tool meanwhile; back on the main thread `Client::open` makes the
first session and the session goes on as before. Restart goes the same way. Stop while it
starts ends the session at once and drops the start; whatever it had started is killed when
its `Prepared` is dropped. A breakpoint changed meanwhile is sent once the session runs. An
adapter on its pipes (lldb-dap) takes the same path; it only spawns, so it is ready at once.

### What an adapter declares

- **Launch or attach** is the start's own word (`Start::is_attach`): a js-debug launch shows
  as a launch in the Debug tool, an attach (`nodeAttach`, the dialog) as attached.
- **Exception breakpoints.** The list was already the adapters' own: the store adds the
  filters a session's adapter reports, and the client sends each adapter only its own. js-debug
  reports `all` ("Caught Exceptions") and `uncaught` ("Uncaught Exceptions"). WEEP's own entry
  for a Rust panic is now listed only where native programs are debugged.
- **Memory, Disassembly, data breakpoints, Show in Memory** stand on a new rung,
  `Rung::NativeDebug`: offered unless every language present that has an adapter has another
  one than the native adapter. A folder of no known language keeps them (a `command` row is
  debugged natively); a JavaScript-only folder does not list them, in the `+` chooser or in
  Goto. A folder with Rust and JavaScript has them, and they answer what the session's adapter
  can.
- **The step filter.** `weep.debugger.skipDependenciesInStepping` adds `**/node_modules/**` to
  js-debug's `skipFiles`. `<node_internals>/**` is always skipped: it is the adapter's own
  default, and `weep.debugger.skipStdlibInStepping` (off by default, for LLDB's sake) would
  otherwise make every step into `require` land in Node's loader. `skipFiles` is part of the
  launch, so a change shows at the next start.
- **The console.** LLDB's "commands" mode line is not shown for another adapter; a typed line
  is the adapter's `repl`, so JavaScript is evaluated as typed.
- **Exit codes.** js-debug sends no `exited` event; its sessions end with `terminated` alone.
  So an end without a code marks the run tab failed only when the user stopped it or the
  adapter was due a code (`Client::gives_exit_code`).
- **A thread's number** in the Debug tool is the adapter's own (`weep_dap::own_id`), not the
  owner's id with the session in it. For js-debug it is not shown at all (the closing pass'
  fixes): its ids are 0 or 1 in every process and said nothing (`1: tid=0 "npm [pid]"`), its
  names carry the process id, so a row reads `1: "main.js [4242]"` (`DebugSession::thread_ids`,
  lldb-dap's alone; WEEP's form, Fleet's JavaScript debugging not probed).
- **The attach dialog** hands a process to the adapter of a language present when the process
  is that adapter's own (`weep_dap::attach_to`: a program called `node` under js-debug); every
  other process, and every process in a folder without JavaScript, goes to the native adapter
  as before. The dialog itself lists nothing new.

## What js-debug does (seen, 1.117.0)

- The first session answers `initialize`, sends `initialized` as soon as `launch` arrives,
  answers `launch` after `configurationDone`, then sends `startDebugging` with
  `{type, name: "<script> [<pid>]", __pendingTargetId}`. It has no threads (`threads` answers
  an empty list) and verifies no breakpoint.
- A child sends `initialized` **twice** (before and after its `launch` is answered); the
  second must be ignored.
- A forked Node process is a child of its parent's session, not of the first: the tree is
  nested.
- Thread and frame ids happen to be unique across the server's sessions (thread 0, then 1);
  breakpoint ids happen to agree. Neither is relied on.
- `allThreadsStopped` and `allThreadsContinued` are `false`. A `continued` event precedes the
  first `stopped` at a breakpoint.
- `supportsTerminateRequest` is `false`. Stop is `disconnect` with `terminateDebuggee`; the
  children then end (`terminated` on each) and **the first session says nothing more**: no
  answer to `disconnect`, no `terminated`, and the server keeps listening. The tree ends the
  session itself once every child is gone.
- When the debuggee ends by itself the first session does send `terminated`.
- With `outputCapture: "std"` the program's output arrives on the first session, with Node's
  own "Debugger attached." and "Waiting for the debugger to disconnect..." on stderr.
- `supportsRestartFrame`, `supportsSetVariable`, `supportsReadMemoryRequest` are `true`;
  `supportsFunctionBreakpoints` is `false`.
- Node 24 runs a `.ts` file itself; a breakpoint in it binds with no map. For compiled output
  the map beside the `.js` is read and the breakpoint in the `.ts` source binds.
- A socket path longer than a socket's name fails with `listen EINVAL`.

## Ids and keys

Fleet's, used verbatim: the run.json types `node`, `nodeAttach`, `browser` and their fields
above; the `debug/*` actions (unchanged).

WEEP's own: the run.json fields `weep.port`, `weep.host`, `weep.webRoot`; the environment
variable `WEEP_DAP_TCP`; the folders `adapters/` and `browser-profiles/` in WEEP's config
folder. No new action, no new settings key (`weep.debugger.skipDependenciesInStepping` is
M9's, with one more meaning).

## Constants (estimates all)

| Constant | Value | Where |
|---|---|---|
| How long a server may take to say where it listens | 20 s | `server.rs`, `ANNOUNCE_TIMEOUT` |
| The longest socket path asked for | 100 bytes | `server.rs`, `SOCKET_PATH_LIMIT` |
| The bits a session's own id keeps | 40 | `tree.rs`, `SHIFT` |
| The first alias of a child's id that does not fit | 2^39 | `tree.rs`, `ALIAS` |
| How long the attach check waits for an inspector and its answer | 5 s | `js.rs`, `ATTACH_CHECK` |
| How old a partial install folder is before it is removed | 10 min | `install.rs`, `STALE_PARTIAL` |
| The tree's first breakpoint id | 2^20 | `tree.rs`, `BREAKPOINT_BASE` |
| The largest archive read | 16 MiB | `install.rs`, `SIZE_LIMIT` |
| The download's timeout | 120 s | `install.rs` |
| The words of the missing-adapter text, the install link and its toasts, the refusals of `js_debug.rs`, the attach check's refusals, the missing node's | | `adapters.rs`, `workspace/debug.rs`, `js_debug.rs`, `js.rs`, `server.rs` |

## Drawing, and the tui skin

Nothing new is drawn. The Debug, Breakpoints and Debugger Console tools, the floating panel,
the run tab and the notification are the forms they were, in both skins.

## Tests

`crates/weep-dap/tests/js.rs`, against the real js-debug (each skips itself, saying why,
without js-debug or node; two more need `tsc` and a Chromium):

| Test | What it shows |
|---|---|
| `a_script_stops_in_a_child_session_and_its_fork_in_another` | the breakpoint hit in a child session under the owner's id, threads of every session in one answer, frames, locals, evaluate (watch, hover, repl), the fork's own session, a child ending without ending the session, the output, nothing left |
| `a_condition_and_a_log_message_are_the_adapters` | a conditional breakpoint and a log point |
| `the_adapter_declares_its_exception_filters_and_stops_on_them` | `all` and `uncaught`; a caught throw passed, an uncaught one stopped on, `exceptionInfo` |
| `a_typescript_file_stops_where_it_was_written` | Node's own type stripping |
| `compiled_typescript_stops_in_its_source_through_the_map` | `tsc --sourceMap`, the breakpoint in the `.ts` (needs `tsc`) |
| `a_command_line_is_debugged_through_its_node_children` | `npm run start`, scratch npm cache |
| `a_frame_is_restarted` | `restartFrame` |
| `a_running_process_is_attached_to_by_its_port`, `…_by_its_id` | `--inspect-brk` on a free port; a plain process by pid (skipped when port 9229 is taken); a stop detaches and the process runs on; attached to again with its inspector already open |
| `attaching_by_id_refuses_a_port_another_process_holds` | the attach check: port 9229 held by one Node process, an attach to another refused with both pids named, neither signalled |
| `stopping_leaves_no_process_behind`, `dropping_the_client_…`, `killing_the_client_process_…` | no node and no server after Stop, after a drop, and after SIGKILL of the owning process (the test binary run again as a helper) |
| `a_page_stops_in_a_headless_browser` | Chromium `--headless=new`, a page served by the test on 127.0.0.1, scratch home and profile, no network: the stop in the served script's file under the web root, DOM evaluation, the browser gone after Stop |

Every process a test starts outside the session (a debuggee, the helper owning a session, an
lldb test's loop) is held by a guard that kills and reaps it when the test ends, a failed
assertion included: a debuggee left behind would keep Node's inspector port open. The two
tests on port 9229 take a lock, so they never run at once.

Plus `server.rs` (js-debug reached over TCP; the socket's folder, `/tmp` when the base is too
long), `install.rs` (a checked archive unpacked; a wrong hash, size or content refused whole;
two unpacks at once, a stale partial folder removed and a young one left), `js.rs`,
`adapters.rs` (an installed release found without a node on `PATH`), `tree.rs` (ids, aliases;
against a first session the test plays itself over a socket pair: a stop between a file's
new list and its answer names the old breakpoint, an old list's late answer is dropped), and
in the app `js_debug.rs` (the three rows), `pack.rs` (the rows' adapter, the rung, the attach
choice).

Results on 2026-12-08: js tests 14 passed (with tsc and chromium); `cargo test -p weep` 682
passed; `cargo test --workspace --exclude weep` all passed, lldb-dap's 19 among them (run
with `nix-shell -p lldb vscode-js-debug`).

After the review's fixes (2026-12-08): `weep-dap`'s unit tests 58 passed (inside
`nix-shell -p vscode-js-debug nodejs`); `tests/js.rs` 17, all passed alone, and 16 of 17 with
four threads (the flake under "Left"), with `WEEP_TEST_NODE_MODULES` naming a scratch
`vitest` and `jest`, `tsc` and Chromium; lldb-dap's 19 passed (the attach one skips itself:
`ptrace_scope` 1); `cargo test -p weep` 695 passed.

## Seen on a screen

After the review's fixes (2026-12-08, `xprobe.py`, display 187, Fleet skin only, js-debug
1.117.0 and Node 24.22.3 from nixpkgs on `PATH`, scratch `HOME` and a short `TMPDIR`; a
folder with `main.js` and a `node` row): F9 on line 2, Alt+Shift+R on the row. 120 ms after
the key the window had painted again: the run tab "main" with the adapter's command line,
the Debug tool open (its rows hidden under two Smart Mode toasts, so "Starting…" itself was
not read). After 8 s: stopped on line 2, the thread `main.js [<pid>]`, frames from
`global.add`, the scopes "Local: add", "Closure", "Global", "Debugger attached." in the run
tab. Shift+F5: the Debug tool back to its empty state, the run tab's badge red. No node or
js-debug process was left. The thread row still reads `1: tid=0 "main.js [<pid>]"`.

Before:

Through `xprobe.py` (Xvfb, scale 2), **Fleet skin only**, a folder with `main.js` (which forks
itself) and a `node` row in `.fleet/run.json`, js-debug from nixpkgs on `PATH`:

- F9 set the breakpoint; Alt+Shift+R on the row started the session: the run tab "debug main"
  with the adapter's command line and the program's output, the Debug tool with the thread
  `main.js [<pid>]`, its frames (`global.add` on top), the scopes "Local: add" and "Global",
  the execution line on line 3.
- F5: the forked process stopped at the same breakpoint; two threads listed, the second one's
  frames shown.
- Go to Action "memory": "Nothing found" in this JavaScript-only folder.
- Shift+F5: the session ended, the Debug tool back to its empty state, the run tab's badge
  red (as after any Stop).

**Not seen:** the tui skin (nothing new is drawn, but it was not run); the Breakpoints tool
without the Rust panic row; variables expanded, watches, hover, the console; a browser
session; the attach dialog on a node process; the missing-adapter notification and its
install link (the download was never clicked in the app; the pinned archive was fetched once
by hand with curl to take its size and hash); a Rust-only folder (its quiet is covered by
`pack.rs`'s tests: no `node` type's module, no attach choice, the native tools kept; nothing
of this lane starts a process before a debug session does). In the shots the thread row still
read `tid=<owner's id>`; that was changed afterwards and is covered by a unit test only.

## Left, and out

- **Windows**: no process group and no watchdog for the server (the Job Object above), and the
  server on a TCP port any local user can reach (the named pipe above); both left because
  they cannot be compiled here. Nothing of this lane was run on Windows or macOS.
- `a_running_process_is_attached_to_by_its_id` timed out twice in three runs of the whole file
  with four test threads (once before any change of the review's fixes, with only the test
  guards in), waiting for an answer from js-debug after the pause; alone it passed every time
  (five runs). Not looked into further.
- Set variable: no client call (M8 has none for LLDB either). js-debug supports it.
- js-debug's rich `output` (objects with a `variablesReference`) is shown as its text.
- `skipFiles` is not toggled in a live session; breakpoints in `.html` and `.vue`.
- The `npm` and test rows' Debug: the function is there (`js_debug::debug_command`), the rows
  are the other lanes'.
- A refusal's sentence ("WEEP debugs 'cargo', 'node', … configurations") names the web types
  in every workspace.
- Node's own "Debugger attached." and "Waiting for the debugger to disconnect..." show in the
  run tab as stderr.
- Out: hot swap and Live Edit (they need a DevTools client of WEEP's own), profiling, Bun.

## For the merger

`// web pack merge:` stand-ins:

- `weep_dap::js::node`: `node` on PATH; wire to weep-toolchain's node kind (lane `package`).
- `js_debug::folder_and_environment`: a row's folder and environment, by posing as a `command`
  row; take them from `weep-run` once it resolves `node` rows (lane `package`).
- `js_debug::debug_command`: what the `npm`, `vitest`, `jest` and `mocha` rows' Debug calls;
  wire it in `pack::debug_start`.

Shared files touched: `weep-lang/src/table.rs` (`adapter` on `WEB`; `run_types: ["node",
"nodeAttach", "browser"]` on JavaScript's row, where the other lanes' types join),
`pack.rs` (one block after `adapter`, `Rung::NativeDebug`, three old tests adjusted),
`workspace.rs` (four lines after `debug_views`), `workspace/workbench.rs` (after `present`),
root `Cargo.toml` (`sha2`, `flate2`, `tar`). `keymap.rs` is untouched. For the tables:
`docs/weep-ids.md` gets the three run.json fields and `WEEP_DAP_TCP`; `docs/fleet-probe.md`
the constants and the Fleet field names' source; rule 4 the release-archive install.

## Commands

S is a scratch folder; everything of the web runs with a scratch home.

```sh
nix-shell -p vscode-js-debug typescript chromium --run \
  'HOME=$S/home XDG_CACHE_HOME=$S/home/.cache XDG_CONFIG_HOME=$S/home/.config \
   XDG_DATA_HOME=$S/home/.local npm_config_cache=$S/home/.npm WEEP_CONFIG_DIR=$S/home/weep \
   CARGO_HOME=<the real ~/.cargo> cargo test -p weep-dap --test js'
nix-shell -p lldb --run 'cargo test -p weep-dap'          # lldb-dap's tests
nix-shell --run 'cargo check -p weep --tests'             # the app (the repo's shell.nix)
nix-shell --run 'HOME=$S/apphome WEEP_CONFIG_DIR=$S/apphome/weep … cargo test -p weep'
# on a screen: js-debug on PATH inside the repo's shell
nix-shell --run "PATH=<js-debug>/bin:\$PATH python3 tools/fleet-probe/xprobe.py \
  --scratch $S/x --display 87 run <scene.json> weep <fixture> $S/shots"
WEEP_DAP_TRACE=1 …                                        # every DAP message on stderr
```
