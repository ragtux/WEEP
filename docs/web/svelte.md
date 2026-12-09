# The web pack, step 7: Svelte

The Svelte lane of step 7 (`docs/web/frameworks.md`: the decisions, the facts, the base lane's
work), done 2026-12-09 on the base lane's merge (`bb8bb8b`). What a `.svelte` file is to WEEP:
its colours, layers, folds and symbols (`crates/weep-syntax/src/svelte.rs`), and its server,
`svelte-language-server` 0.18.8 with `typescript-svelte-plugin` 0.3.53 in vtsls (the row in
`crates/weep-lang/src/table.rs`, the tests in `crates/weep-lsp/src/frameworks/svelte.rs`).

## What was built

### The grammar's queries (`weep-syntax/src/svelte.rs`, on Fleet's `textAttributes` keys)

- **Colours**: the markup's as HTML's (`markup.rs`'s query first); a block's or a tag's word
  with its sigil as one keyword (`{#if`, `{:else if`, `{/each`, `{@html`, `{@render`,
  `{@const`, `{@debug`, the snippet's `{#snippet`), `as` too, the braces `punctuation`; a
  component (a tag name with a capital first) and Svelte's own elements (`svelte:head`,
  `svelte:window`…) `tagName.custom.html`; a snippet's name `identifier.function.call`; the
  names a block binds (`as item, i (item.id)`, `{:then v}`, `{:catch e}`, a snippet's
  parameters) `identifier.parameter`; a shorthand attribute (`{name}`, `{...rest}`)
  `identifier.variable`. A directive (`on:click`, `bind:value`, `class:active`, `use:tip`,
  `transition:fade`) is one `attribute_name` node in the grammar, so it paints whole as
  `attributeName.html`: a capture cannot take part of a node, and Fleet has no key that would
  tell a directive from an attribute. Runes (`$state(0)`, `$derived(…)`, `$props()`) are calls
  in the script's layer and paint as calls.
- **Layers**: a `<script>` is JavaScript and a `<style>` CSS unless `lang` (or `type`) names
  another (the base lane's); and every `{…}` that holds one expression is a TypeScript layer of
  its own: in text, in an attribute or a directive's value (inside a quoted value too, the rest
  of which stays the value's colour), `{#if}`'s and `{:else if}`'s condition, `{#each}`'s
  collection, `{#key}`'s value, `{@html}`, `{@render}`, `{@const}`, `{@debug}`. TypeScript
  because its grammar reads the JavaScript a component without `lang` has, and a TypeScript
  component's markup is TypeScript; an injection query cannot see the script's `lang` from the
  markup. Left as the host's text: the names a block binds (patterns, no expression),
  `{#await p then v}` (the grammar gives the promise and the pattern one node), the shorthand
  attributes.
- **Fragment layers** (WEEP's `(#set! weep.fragment)`, `layers.rs`; named `weep.quiet` until it was
  merged with the Astro lane's identical property): an expression parsed as a
  program is a statement to the grammar, so `use:tip={{ text, at: 'top' }}` (an object
  literal) reads as a broken block, and a half-typed `{count.}` is broken too; the server
  reports what is wrong. A fragment's syntax errors are no problems (`errors`, `problems`),
  it declares no symbol (an arrow function in `on:click` is none), and a comment toggled on
  its line takes the markup's marks (`language_at`), while selection, brackets and folds read
  it as any layer.
- **Folds**: a block from the end of its opening tag to its closing tag
  (`{#if … }…{/if}`), and each later branch (`{:else if}`, `{:else}`, `{:then}`, `{:catch}`)
  from the end of its tag to the next branch's tag or the closing tag; the elements as HTML's.
  `{#each}`'s `{:else}` folds only with its block: the grammar gives that branch its tag
  alone, its content standing beside it.
- **Symbols**: the elements as HTML's, inside blocks too (HTML's walk stopped at a node that
  is no element: `markup::html_element` is now one element's row, walked round by
  `svelte::walk`), and each `{#snippet name(…)}` as a function with its signature, its
  content under it. The script's and the style's own symbols under their rows, as before.
- **Tests**: `crates/weep-syntax/tests/svelte.rs` (the keys, the layers and what is no
  layer, quiet errors, `language_at`, folds, symbols); `tests/trees.rs` has Svelte in the
  random-edit test (1,750 rounds against fresh parses, the layers included) and in the
  highlight-reference test (the tree's spans equal tree-sitter-highlight's); its text's
  script has no `lang`, as HTML's: with two patterns naming one range tree-sitter-highlight
  opens a layer for each.

### Decision 9: the expressions as layers (measured)

Release build, `SyntaxTree` as the document uses it, on a generated component (the script,
then 400 times an `{#each}` with an `<li>` holding a `class:` directive, a quoted attribute
with two expressions, an `on:click` arrow function and two text expressions, and an `{#if}`
with `{:else}`): 1,606 lines, 87 KB, 3,200 expressions; and its first 151 lines (290).

| | Without expression layers | With them |
|---|---|---|
| 1,606 lines: first parse | 233 ms | 242 ms |
| 1,606 lines: a reparse per typed char (inside an expression) | 154 ms | 167 ms |
| 1,606 lines: highlight of a view of 60 rows from the tree | 0.38 ms | 1.17 ms |
| 1,606 lines: symbols | 3 ms | 3 ms (11 ms before quiet layers were left out of them) |
| 151 lines: a reparse per typed char | 2.6 ms | 3.2 ms |
| 151 lines: highlight of 60 rows | 0.38 ms | 1.13 ms |

Most of the big file's time is the grammar's own: `tree-sitter-svelte-ng` 1.0.2 parses those
87 KB in 173 ms and takes 141 ms per typed char incrementally (tree-sitter alone, no WEEP),
where HTML's grammar takes 16 ms and 12 ms on the same text; the expression layers add some
9 %. Parsing is off the thread that draws, and a component is seldom past a few hundred
lines. Semantic tokens alone would colour the identifiers only (no strings, numbers,
operators, keywords), only once the server runs and answers, and nothing with Smart Mode
off; with layers the server's tokens still paint over them where it sends any. So: layers,
quiet ones.

### The server (`weep-lang/src/table.rs`'s `SVELTE_SERVER`, `weep-lsp`, the app)

- **Settings**: the server never asks (`workspace/configuration`); it reads
  `initializationOptions.configuration.{svelte, typescript, javascript, css, scss, less,
  html, emmet, prettier}` at its start and `workspace/didChangeConfiguration`'s
  `settings.{…}` after. The row has the eight further sections (`weep.typescript.*` with type
  acquisition off, `weep.javascript.*`, `weep.css.*`, `weep.scss.*`, `weep.less.*`,
  `weep.html.*`, `weep.emmet.*`, `weep.prettier.*`), `push_settings` (each pushed under its
  name at every change, as the JSON server's), and the new field `Server::init_settings_at:
  Some("configuration")`: `ServerCommand::set_init_settings` lays the pushed settings into
  `initializationOptions` under it at the start (`workspace/smart.rs`'s `start_server`, and
  the tests' `frameworks::start_with`). The server lays what it is sent over what it had
  (`defu`): a key the user removes keeps its old value until the server starts again, except
  `svelte.plugin.svelte.compilerWarnings`, which it takes whole.
- **`isTrusted: true`** (decision 5) in the row's `initializationOptions`: the server runs the
  project's `svelte.config.js`, its preprocessors and its Prettier with plugins, as ESLint runs
  the project's configuration; it runs only with Smart Mode on. `tsGoContentMapperOptions` is
  not sent (TypeScript 7's mapper stays off).
- **Script files** (`Server::told_of`): a save sends `$/onDidChangeTsOrJsFile {uri}` (the base
  lane's; the server reads the file again). Measured: a `.ts` file edited and not saved is not
  seen by the server (it reads script files from the disk), so `frameworks_changed` now sends
  `{uri, changes: [{text}]}` with the whole text, 300 ms after the last edit of a JavaScript or
  TypeScript file (`TOLD_AFTER`, an estimate), to the Svelte servers whose root holds the file
  (whether or not a server runs on the file itself); a save or close cancels the wait, and a close of such a file sends `{uri}` again, so dropped edits are dropped there
  too. Files created and deleted: the server watches the workspace itself (chokidar, `.git`
  and `node_modules` left out) when the client registers no watchers, which WEEP does not
  (`didChangeWatchedFiles.dynamicRegistration` is not offered): a new `.ts` and a new
  `.svelte` were seen with nothing sent.
- **`typescript-svelte-plugin` in vtsls** (the base lane's `globalPlugins`): against the real
  servers, go to definition from `main.ts` on a function a component's `<script module>`
  exports lands in `Counter.svelte`, and a rename from `main.ts` renames the declaration in the
  component too. vtsls renames an imported name at its use as an alias
  (`makeCounter as createCounter`) unless `weep.typescript.preferences.useAliasesForRenames`
  is `false` (VS Code's default is the alias too); with it off the rename reaches the component.
- **`html/tag`**: answered (`$0</div>` after `<div>`), but WEEP has no hook on typed text that
  asks a server and edits beside the caret (`docs/web/markup.md`, "Left": HTML's
  `html/autoInsert` waits on the same hook). Left.
- **A project without Svelte installed**: the server reads the component with its own Svelte
  5 (it carries one) and says nothing (`window/showMessage` none; its log only). Nothing to
  quiet.

### Against the real server (`crates/weep-lsp/src/frameworks/svelte.rs`)

| Test | What it holds |
|---|---|
| `the_svelte_server_completes_a_components_script` | The base lane's: completion in the script |
| `a_svelte_5_page_answers_in_its_script_markup_and_style` | A Svelte 5 page (runes, a child component, a `.ts` module, the project's Svelte 5 linked): problems in all three parts (TypeScript's type error in the script, `Cannot find name` in the markup, the compiler's missing `alt`, the unused CSS rule), completion in the markup (`toPrecision`), the style (`color`) and a component's tag (`Child`), hover in all three, definition from a tag to `Child.svelte` and from a call to `lib.ts`, `html/tag` |
| `settings_reach_the_server_at_the_start_and_on_change` | `compilerWarnings` ignoring `a11y_missing_attribute` at the start silences it; pushed as `error` it comes back as an error |
| `a_svelte_4_project_is_read_as_svelte_4` | A component with `export let`, `$:`, `on:click`, `<slot />` in a project with `svelte@4`: completion, hover of a `$:` value, no problem of its syntax |
| `a_project_without_svelte_is_read_with_the_servers_own` | Completion, nothing shown to the user |
| `script_files_edited_and_created_reach_the_server` | An export added to an unsaved `.ts` is not seen until `$/onDidChangeTsOrJsFile` brings its text; a `.ts` and a `.svelte` created on disk are seen |
| `script_files_see_components_through_the_typescript_plugin` | vtsls with the plugin: definition and rename from `.ts` into `.svelte` |

Run them with the scratch installs and a scratch home (nothing is downloaded):

```
cargo test -p weep-lsp --no-run
HOME=<scratch> XDG_CONFIG_HOME=… XDG_DATA_HOME=… XDG_CACHE_HOME=… npm_config_cache=<scratch> \
  WEEP_TEST_NODE_MODULES=<a node_modules with svelte-language-server typescript-svelte-plugin typescript@6> \
  WEEP_TEST_SVELTE4=<a node_modules with svelte@4> PATH=<vtsls>:$PATH \
  target/debug/deps/weep_lsp-<hash> frameworks::svelte --test-threads=1
```

Plain tests: `weep-lsp`'s `servers::svelte_gets_its_settings_at_the_start_and_is_trusted`,
`weep-lang`'s rows test (`push_settings` and `init_settings_at` only where they belong).

## What was seen

On Linux under `tools/fleet-probe/xprobe.py` (display 250, scale 2), 2026-12-09, the release
build of this lane, with a scratch `HOME`, XDG folders, npm cache and `CARGO_HOME`, and only
vtsls 0.3.0 and `svelteserver` (the scratch install above) added to `PATH`. The scene is
`tools/fleet-probe/scenes/web-svelte.json` (it sets `autoSave` off, so an edit stays unsaved);
its fixture is described in it. Nothing was written to the scratch home, npm cache or
`CARGO_HOME`.

| Surface | Fleet skin | tui skin |
|---|---|---|
| The page: the script as TypeScript with its runes as calls, the blocks' words and sigils as keywords, `as`, the bound names, `svelte:head` and `Child` as custom tags, the directives as attribute names, every `{…}` coloured as TypeScript (inside a quoted attribute too), the snippet's name | Seen | Seen |
| The server's problems in the three parts inline (the missing `alt`, the unused selector, a list item's a11y warning), its "Runes mode" code vision row, a colour underlined in the style | Seen | Seen (dashed underlines) |
| Completion in the markup after `{lib.` (`greet`) | Seen | Seen |
| Completion in the style | Seen | Not seen |
| Ctrl+B in `main.ts` on `makeCounter` opens `Counter.svelte` at the declaration (vtsls with `typescript-svelte-plugin`) | Seen | Not seen |
| `lib.ts` edited and not saved (its tab's dot): the page completes its new export `bee` | Seen | Seen (`bee` beside `greet`) |
| `{#each}` and `{#if}` folded to `{#each …}...{/each}` and `{#if …}...{/if}` | Seen | Not seen |

The screenshots are kept outside the repository. The quiet rule needs nothing new: the only
traffic this lane adds (`$/onDidChangeTsOrJsFile` with a text) goes to a running Svelte
server, which starts only for a `.svelte` file opened with Smart Mode on.

## A script file's text: what it costs (the review, 2026-12-09)

The review found every edit of a TypeScript or JavaScript file sending its whole text to every
Svelte server, whatever its root. Measured against the real server (0.18.8, a scratch HOME) with
a 5,000-line `lib.ts` (337 KB) imported by a page, by a temporary test (not kept) sending
`$/onDidChangeTsOrJsFile` with the whole text, one char longer each time, from the debug build:

| Sent | WEEP's side (JSON and the pipe) | The server's CPU over the next 4 s | The next completion |
|---|---|---|---|
| 100 times, once a keystroke | 0.7 ms each, 70 ms in all | 330 to 450 ms | 180 ms |
| Once | 0.7 ms | 90 ms (mostly its idle work in those 4 s) | 186 ms |

Per keystroke that is 337 KB through the pipe, about 0.7 ms of WEEP's main thread beside the
text's copy, and about 3.5 ms of the server's CPU; the answer to the next request does not
change. Ranges would cut the bytes but not safely (see "Left"), so the choice is a debounce:
the text goes 300 ms after the last edit (`TOLD_AFTER`), read from the document then (nothing
is copied per keystroke for it), once a buffer version, only to the servers whose root holds the
file. A save or a close in the meantime sends `{uri}` (read the disk) and cancels the wait.

## Left

- **`{#each}`'s `{:else}` as a fold of its own**: the grammar's node holds the tag alone.
- **`{#await p then v}`'s promise as code**: one node with the pattern; a layer would read
  `then v` as broken.
- **A directive's prefix in a colour of its own**: one node; needs a grammar that splits it.
- **Closing a tag while typing** (`html/tag`) and linked editing: the hook on typed text that
  HTML's server waits on too.
- **The project checker** (`svelte-check`): decision 10, out of step 7.
- **The script file's edits as ranges** rather than the whole text after a pause: the server
  applies a batch's ranges against the old text's line offsets and drops every change for a file
  it holds no snapshot of, so ranges would need WEEP to know what the server holds; the whole
  text heals itself.
- **A script file edited before the server started**: the server reads the disk then; the
  next edit brings the text.
- **The grammar's slowness on a big component** (141 ms per char at 1,600 lines, all the
  grammar's own incremental parse): upstream's to look at.
- **The colours against Fleet**: Fleet's Svelte plugin (rung 0) not measured under `xprobe.py`.

## Out

- Svelte's TypeScript 7 mapper (`tsGoContentMapperOptions`), SvelteKit's own tools (routes,
  `+page` generation), the `$/getCompiledCode` view (VS Code's "Show compiled code"),
  `$/getFileReferences` and `$/getEditsForFileRename` (a file rename's import edits), none of
  which this lane wired.
