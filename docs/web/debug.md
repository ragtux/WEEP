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
| `crates/weep-dap/src/server.rs` | An adapter that is a server: started with the address to listen on, a connection per session. A Unix socket in a folder only the user can enter (TCP on 127.0.0.1 where there are none or the path is too long); its process group, killed whole on drop; the watchdog that kills the group when WEEP is gone |
| `crates/weep-dap/src/tree.rs` | `Client`: one debug session as its owner sees it, over every session the adapter asks for with `startDebugging`. Ids, joins, breakpoints for every session, stops one at a time, the end |
| `crates/weep-dap/src/client.rs` | `Connection` (the former `Client`): one session on one link, the adapter's own process or a server's connection. `startDebugging` is handed to the tree; `Start::Configured` sends an adapter's own arguments |
| `crates/weep-dap/src/js.rs` | js-debug's `launch` and `attach` for Node and Chrome/Edge as `Start`s, "debug this command line under Node", where a browser is, the `node` stand-in |
| `crates/weep-dap/src/adapters.rs` | `js-debug` beside `lldb-dap`: found on `PATH` or in WEEP's `adapters` folder, the words for a missing one, `attach_to` (which running processes are an adapter's own) |
| `crates/weep-dap/src/install.rs` | The pinned release archive: download on the user's click, size and SHA-256 checked, unpacked beside its final folder and moved into place |
| `crates/weep-dap/tests/js.rs` | The client against the real js-debug (14 tests, below) |
| `crates/weep-lang/src/table.rs` | `adapter: Some("js-debug")` on the four web rows; the run types `node`, `nodeAttach`, `browser` on JavaScript's row |
| `crates/weep/src/js_debug.rs` | A run.json row of the three types as js-debug's start, by Fleet's field names; the browser's profile folder; `debug_command` for the other lanes' rows |
| `crates/weep/src/pack.rs` | `debug_start` (the adapter's module by its name), `adapters_dir`, `adapter_to_install`, `attach_start`, the rung `NativeDebug` |
| `crates/weep/src/workspace/debug.rs` | A row its adapter's module reads is started without a command; the missing adapter's notification with its install link; the attach dialog's choice handed to the language's adapter when the process is its own |
| `crates/weep/src/debugger.rs` | An end without an exit code is a failure only when a code was due or the user stopped; the console's first lines for an adapter of its own |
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
  unchanged).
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
any local user, and a debug adapter runs code. Where there are no Unix sockets (Windows) or the
path would not fit a socket's name, it asks for port 0 on 127.0.0.1 and reads the port from the
announcement. `WEEP_DAP_TCP` in the environment forces TCP (a way out, not a setting).

**Leftovers.** The server and all it starts run in a process group of their own
(`process_group(0)`), killed with SIGKILL when the `Client` is dropped. For WEEP itself being
killed there is a watchdog: a `/bin/sh` in a group of its own that reads a pipe only WEEP
holds and kills the server's group when the pipe ends. Tested: stop, drop, and SIGKILL of the
owning process each leave no node and no server (`tests/js.rs`). **Windows has neither** (no
process groups in the standard library; a job object is the way): there the server is
terminated on drop and its debuggees are left to js-debug. Not built, not tested.

### Installing the adapter

A missing js-debug is a notification with what was looked for and a link, "Install into WEEP's
folder" (the servers' words). On the click only, `weep_dap::install` fetches
`js-debug-dap-v1.117.0.tar.gz` from the project's GitHub release, checks its size (1 216 795
bytes) and SHA-256 (`ad8d04ed…0772`, of the archive as downloaded on 2026-12-08) and unpacks it
into `adapters/js-debug/1.117.0/` in WEEP's config folder, moved into place only when whole.
WEEP then runs `node <folder>/js-debug/src/dapDebugServer.js`.

- **What is sent, where:** one HTTPS GET to `github.com` (redirected to GitHub's release
  storage) with the user agent `weep/<version>`. Nothing else, and never without the click.
- **Never updated.** The version is pinned in the source; a newer adapter is a newer WEEP.
- Lookup order: `js-debug` on `PATH` (nixpkgs' `vscode-js-debug`), then WEEP's folder.
- A browser is **found, never downloaded** (`PATH`: `google-chrome-stable`, `google-chrome`,
  `chromium`, `chromium-browser`, `chrome`; macOS's and Windows's usual places; Edge the same
  way), or named by the row's `browserExecutablePath`.

This is a second kind of install beside "a package manager installs a package": the merger
should say so where rule 4 is recorded.

### The run.json types

Fleet's field names, read out of Fleet 1.48.261's `documentation.yaml` and the task classes of
its JavaScript plugin (names only):

| type | Fleet's fields | to js-debug |
|---|---|---|
| `node` | `file`, `nodeOptions`, `appOptions`, `nodeExecutablePath` | `pwa-node` launch: `program`, `runtimeArgs`, `args`, `runtimeExecutable` |
| `nodeAttach` | `pid`, `kind` (`node`) | `pwa-node` attach: `processId` |
| `browser` | `url`, `commandLineOptions`, `browserKind` (`chrome`), `browserExecutablePath` | `pwa-chrome` launch: `url`, `runtimeArgs`, `runtimeExecutable` |

with `workingDir`, `environment` and `environmentFile` as on every row. `nodeOptions`,
`appOptions` and `commandLineOptions` are lists of strings in Fleet; one string is split at
spaces. Always sent: `sourceMaps: true`, `outputCapture: "std"` (the process's own stdout and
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

### What an adapter declares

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
| The tree's first breakpoint id | 2^20 | `tree.rs`, `BREAKPOINT_BASE` |
| The largest archive read | 16 MiB | `install.rs`, `SIZE_LIMIT` |
| The download's timeout | 120 s | `install.rs` |
| The words of the missing-adapter text, the install link and its toasts, the refusals of `js_debug.rs` | | `adapters.rs`, `workspace/debug.rs`, `js_debug.rs` |

## Drawing, and the tui skin

Nothing new is drawn. The Debug, Breakpoints and Debugger Console tools, the floating panel,
the run tab and the notification are the forms they were, in both skins.

## Hand-over (kept current; state of 2026-12-08)

**Done and tested** (library): `server.rs`, `tree.rs`, `client.rs` (Connection), `js.rs`,
`install.rs`, `adapters.rs`, `tests/js.rs`: 14 tests pass against js-debug 1.117.0, with
`tsc` and Chromium present (`compiled_typescript…` and `a_page_stops…` skip without them).
lldb-dap's 19 tests passed after the tree went in (run once more before the merge).

**Done, compiled, unit-tested, not yet seen on a screen** (app): `js_debug.rs`, `pack.rs`
(`debug_start`, `adapter_to_install`, `attach_start`, `Rung::NativeDebug`),
`workspace/debug.rs` (the start, the install link, the attach dialog's choice), `debugger.rs`
(exit codes, console intro), `breakpoints_tool.rs` (`native`). The install link's download was
never clicked in the app; `install::unpack` is unit-tested, and the pinned archive was
downloaded once by hand with curl to take its size and hash.

**Corrections to the text above, found after it was written:**

- Attach by process id: js-debug's `processId` is resolved by VS Code, not by the DAP server
  (the server just connects to 9229 and fails). So `js::node_attach_pid` runs
  `node -e "process._debugProcess(<pid>)"` first (`Configuration::before`, run by
  `Client::start`) and attaches to 127.0.0.1:9229. One process at a time: the port is Node's
  fixed default.
- Source maps: js-debug's defaults say `${workspaceFolder}`; without the internal
  `__workspaceFolder` argument a breakpoint in a compiled file's source never binds (spelling
  out `outFiles` and `rootPath` did not help). `js.rs` sends `__workspaceFolder` (the
  workspace root; the web root for a browser).
- A pause's stop came back with reason "step" once (attach by id test); the test takes both.

**Next, in order:**

1. `cargo test -p weep` green (three old `pack.rs` tests were adjusted for the new rung and the
   new run types; a run was under way when this was written).
2. See it on a screen through `xprobe.py`, both skins: fixture and scene are in the scratchpad
   (`dbg/tools/mkfx.sh`, `dbg/tools/js-debug-scene.json`; remake them if the scratchpad is
   gone: a folder with `main.js` that forks itself and a `node` row in `.fleet/run.json`; F9 on
   a line, Alt+Shift+R on the row, F5, Shift+F5). Also a Rust-only fixture: Goto lists Memory
   and Disassembly, nothing of js-debug starts.
3. `cargo fmt --all`, clippy on what was touched, `cargo test --workspace --exclude weep`,
   lldb tests again, then the final pass over this document.

**Left, known:** Windows has no process group or watchdog for the server; `Server::start`
blocks the caller while node starts (a fraction of a second, on the main thread); set
variable has no client call (M8 has none for LLDB either); js-debug's rich `output` (objects
with a `variablesReference`) is shown as its text; `skipFiles` is not toggled in a live
session; breakpoints in `.html`/`.vue`; the `npm` and test rows' Debug (the function is
there: `js_debug::debug_command`).

**Stand-ins for the merge** (`// web pack merge:` in the code):

- `weep_dap::js::node`: `node` on PATH; wire to weep-toolchain's node kind (lane `package`).
- `js_debug::folder_and_environment`: resolves a row's folder and environment by posing as a
  `command` row; take them from `weep-run` once it knows `node` rows (lane `package`).
- `js_debug::debug_command`: what the `npm`, `vitest`, `jest`, `mocha` rows' Debug calls;
  wire in `pack::debug_start`.
- `weep-lang` table: `run_types: ["node", "nodeAttach", "browser"]` sits on JavaScript's row;
  the other lanes' types join it there.

**Commands** (S = a scratch folder; js-debug from nixpkgs):

```sh
# weep-dap against the real js-debug, tsc and chromium; scratch home and caches
nix-shell -p vscode-js-debug typescript chromium --run \
  'HOME=$S/home XDG_CACHE_HOME=$S/home/.cache XDG_CONFIG_HOME=$S/home/.config \
   XDG_DATA_HOME=$S/home/.local npm_config_cache=$S/home/.npm WEEP_CONFIG_DIR=$S/home/weep \
   CARGO_HOME=<the real ~/.cargo> cargo test -p weep-dap --test js'
nix-shell -p lldb --run 'cargo test -p weep-dap'          # lldb-dap's tests
nix-shell --run 'cargo check -p weep --tests'             # the app (repo's shell.nix)
nix-shell --run 'HOME=$S/apphome WEEP_CONFIG_DIR=$S/apphome/weep XDG_CONFIG_HOME=… \
   CARGO_HOME=<the real ~/.cargo> cargo test -p weep'
WEEP_DAP_TRACE=1 …                                        # every DAP message on stderr
```
