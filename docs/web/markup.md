# The web pack, lane `markup`: HTML, CSS and JSON

Step 3 of the web pack (`docs/roadmap.md`, "The packs", entry 3): HTML, CSS (with SCSS and
Less) and JSON at rungs 0 and 1 of the ladder, with CSS and script inside HTML. Built
2026-12-08 on Linux, in a worktree of its own beside the pack's other lanes. This is the lane's
record for the merger: what was built and where, the decisions, the ids, the estimates, what
was seen on a screen, what is left and what the next lane needs.

## Sources

- The WebStorm probe (`../jetbrains-probe/webstorm/reports/`): `00-synthesis.md`, `01-lang.md`
  sections 2.13, 2.14, 3, 5 and 7, `live.md` section 11. Behaviour only.
- The servers themselves: `vscode-langservers-extracted` as nixpkgs ships it (1.116, VS Code
  1.116's HTML, CSS and JSON servers; the probe's capability table was of npm's 4.10.0). Each
  claim below about a server was seen by asking it (`crates/weep-lsp/src/web_markup.rs` holds
  them as tests).
- Fleet 1.48's own files: its theme files name a set of `textAttributes` keys for HTML and one
  for CSS (`tools/fleet-probe/out/theme-text-attributes.txt`), and its inventory has no action
  id or settings key for HTML, CSS, JSON, schemas, colours, tags or Emmet
  (`out/actions.txt`, `out/settings.txt`; `tailwindcss.languageServerPath` is the one key near
  it, the frameworks lane's).

## What was built, and where

| Where | What it owns |
|---|---|
| `crates/weep-lang/src/table.rs`, `lib.rs` | Rows `html`, `css`, `scss`, `less`; `json` and `jsonc` given the JSON server; TypeScript's configuration files (`tsconfig.json`, `jsconfig.json` and six usual `tsconfig.*.json` names) in `jsonc` by name. Server rows `html`, `css`, `json` on a shared base (`MARKUP_SERVER`). Two new fields of `Server`: `push_settings` and `optional`. `Server::install_folder`: rows that install the same packages share one folder under WEEP's `servers/` |
| `crates/weep-syntax/src/layers.rs` | Embedded languages: a host grammar's injection query names the language of a range, each range is a layer (its own tree) of the host's `SyntaxTree`. `Language::from_injection` (the names an injection may use). HTML's injection query |
| `crates/weep-syntax/src/structure.rs` | `SyntaxTree` carries its layers: parsed with it, told every edit, forked with it. `layers`, `layer_at`, `language_at`. Folds, bracket match, expand and shrink, syntax errors and comments each ask the layer of a place by its own grammar. HTML's element and comment folds, the style sheets' comment folds |
| `crates/weep-syntax/src/markup.rs` | The highlight queries of HTML, CSS, SCSS and Less on Fleet's keys; the symbols of a page and of a style sheet; the corpus that shows why the four grammars' errors are no problems |
| `crates/weep-syntax/src/lib.rs`, `highlight.rs` | The four grammars; `Highlighter::highlight_tree` lays a layer's spans over the host's (`highlight::overlay`); `Highlighter::highlight` of a host goes through its layers; `highlight_reference` is tree-sitter-highlight's own walk, the tests' reference |
| `crates/weep-syntax/tests/markup.rs`, `tests/trees.rs` | The layers, colours, folds, symbols, comment languages; the random-edit tests extended to the four grammars and to layers |
| `crates/weep-lsp/src/client.rs`, `servers.rs` | `Event::Content` (`vscode/content`); settings pushed for a row that says so; the client's `colorProvider` and `documentLink` capabilities; `provides` for the two methods |
| `crates/weep-lsp/src/schemas.rs` | What a schema's address is answered with: WEEP's cache, a fetch when the key allows it, the empty schema, or a refusal. The fetch (`ureq`) |
| `crates/weep-lsp/src/color.rs`, `links.rs` | `textDocument/documentColor` as swatches; `textDocument/documentLink` as targets |
| `crates/weep-lsp/src/web_markup.rs` | The three servers against the real ones |
| `crates/weep/src/workspace/smart/markup.rs` | The app side of the three: the content request, the colours asked for, a link followed |
| `crates/weep/src/workspace/smart/install.rs`, `smart.rs` | An optional server that is missing: no error, said once on this machine. One install serves every row of its package |
| `crates/weep/src/editor.rs` | The comment toggles go by the language at the caret (`comment_language`), and `comment-line` falls back on block marks; `BoxKind::Colour`, a colour's underline in both skins |
| `crates/weep/src/annotations.rs`, `document.rs` | `ColourSwatch`, kept by the document and moved through edits |
| `crates/weep/src/assets.rs`, `skin.rs`, `list_popup.rs`, `assets/icons/weep/file-{html,css}.svg` | The file icons in both skins |
| `crates/weep/assets/themes/*.json`, `tools/fleet-probe/make-weep-themes.py` | Fleet's 22 keys for CSS and the rest of HTML's, with Fleet's values, in the three bundled themes and in the generator's list |
| `tools/fleet-probe/scenes/web-markup.json` | The lane's scene for `xprobe.py` (WEEP only) |

New dependencies, all MIT: `tree-sitter-html` 0.23, `tree-sitter-css` 0.25, `tree-sitter-scss`
1.0 (tree-sitter-grammars), `tree-sitter-less` 1.0 (jimliang). `weep-lsp` now depends on `ureq`
(already in the workspace for `weep-crates`).

## Rung 0: grammars, and embedded languages

### Layers

`weep-syntax` was one grammar a file. A file's `SyntaxTree` now holds, beside its own tree, a
tree for every range of its text that is another language: its **layers**. Nothing in the
mechanism is HTML's:

- A host grammar has an **injection query** (`layers::embeds`), tree-sitter's own format, the
  one the grammars ship and tree-sitter-highlight reads: `@injection.content` is the node whose
  text is the other language; the language is `(#set! injection.language "css")` or the text of
  an `@injection.language` capture (which wins); `(#set! injection.combined)` parses every
  content node of a pattern and language as one text; a content node's children are left out
  unless `(#set! injection.include-children)`. WEEP's one addition: when several patterns
  capture one content node, the last pattern wins (the rule the highlight patterns go by), so a
  query says the default first and the particular after. A name `Language::from_injection`
  does not know makes no layer.
- A layer's own injections are followed too where its language is a host (three deep at most).
- Hosts are opt-in. A grammar whose injections WEEP never coloured keeps none: Rust's macro
  bodies, a Markdown fence, a JavaScript regex or tagged template. Turning one on is giving
  `layers::embeds` its query.
- **Through edits.** A layer's tree is told every edit the host is, which moves the ranges it
  was parsed in, so `language_at` and the painted rows are right between an edit and the next
  parse (the document paints from a tree told the edits while a parse runs off the main thread).
  A parse finds the injections again in the host's new tree and continues each from the old
  layer of its language whose ranges, moved by the edits, are exactly its own; typing inside a
  `<style>` or a `<script>` keeps them so. A layer whose ranges changed otherwise is parsed
  whole. Continuing a tree under *changed* ranges was tried first and did not always give the
  tree a fresh parse gives (seen in the random-edit test, HTML round 9 of the first seed), so
  it is not done.
- **What reads the layers**: the highlighter (a layer's spans lie over the host's, the host's
  show where the layer has none), `folds`, `matching_bracket`, `expand` and `shrink` (inside
  the layer first, then out into the host), `errors` and `problems` (each tree by its own
  grammar's rule), `comments` (the TODO tool), `symbols` (a layer's stand inside the host symbol
  around it), and `language_at(byte)`, which the comment toggles use.
- **Not layered**: `complete-statement`, the gutter marks' declarations (`relations.rs`) and
  the run icons read the file's own grammar only, so neither works inside a `<script>`.

HTML's injection query is WEEP's own on the grammar's two patterns: a `<script>` is JavaScript
and a `<style>` CSS, unless a `type` or `lang` attribute names another language. So
`type="module"` is JavaScript, `type="application/json"`, `importmap` and
`application/ld+json` are JSON, `lang="ts"` TypeScript, `lang="scss"` SCSS, and a kind WEEP has
no grammar for (`text/x-template`) stays HTML's text.

### Tested

- `tests/trees.rs`: for each of the four grammars and for HTML's layers, 6 seeds of 250 random
  edits (one or several before each reparse; the pieces typed include `<style>`, `</style>`,
  `<script>`, `</script>`, so layers come, go, split and join): the incremental trees, layers
  included, equal a fresh parse, node by node. SCSS's grammar, parsing again, once recovered
  from a broken text otherwise than a fresh parse does (as SQL's does); it and Less are let
  off for texts with errors, as SQL is. HTML's own tree, CSS's and the layers inside HTML came
  out the same in every round.
- The same file: the spans the tree gives for the whole text and for random ranges equal
  tree-sitter-highlight's own (with its injection callback answering the embedded languages),
  for texts edited at random. That reference is independent of the layer code. It is right
  only where one pattern alone names a range's language, so the random texts carry no `type`
  attribute; the attribute's cases are held in `tests/markup.rs` directly.
- `tests/markup.rs`: which ranges are layers and of what language, `language_at` at both ends
  of a range, every colour key, folds, brackets, comments, selections growing out of a layer,
  syntax errors reported for the script alone, symbols in order with their depth, layers
  following an edit before the parse and after it, a fork.

### The four grammars

- **Syntax errors are not problems** for HTML, CSS, SCSS and Less
  (`Language::reports_syntax_errors`, as SQL). The corpus in `markup.rs` counts why: of 19
  pieces of markup a browser takes, tree-sitter-html marks 7 (`<p>a < b</p>`, `<p>one<p>two`,
  an attribute's quote left open); of 32 style sheets in use, tree-sitter-css misreads 5
  (`@media (width >= 600px)`, `--empty:;`, `@import … layer(base)`), the SCSS grammar 10 and
  the Less grammar 8 of the same. Their servers say what is wrong. A `<script>`'s JavaScript
  is a layer of JavaScript's grammar and reports its own errors as a `.js` file does.
- **Colours** are on Fleet's own keys, which its theme files name and colour: for HTML
  `tagName.html`, `tagName.custom.html` (a tag with a `-`), `tag.html` (the brackets and the
  doctype), `attributeName.html`, `attributeValue.html`, `entityReference.html`; for the style
  sheets `selector.tag.css`, `selector.class.css`, `selector.id.css`, `selector.pseudo.css`,
  `selector.css` (`&`, `*`, a namespace), `attributeName.css`, `propertyName.css`,
  `propertyValue.css` (a value's word: `red`, `grid`), `keyword.css` (at-rules, `and`, `not`,
  `from`, `to`), `keyword.important.css`, `number.css`, `number.unit.css`, `hex.css`,
  `string.css`, `identifier.function.css`, `identifier.variable.css` (a custom property, a
  `$variable`, an `@variable`), `mixin.css` (SCSS), `punctuation.css`. The 22 keys WEEP's
  bundled themes lacked were added to the three, with Fleet's values, and to
  `make-weep-themes.py`'s list. **Which node paints as which key is WEEP's reading of the key
  names**, set against Fleet's own screen by eye, not by pixel ("What was seen" lists what
  agrees and the three places that do not).
- **Folds**: an element from the end of its start tag to its end tag, a `<!-- -->` comment
  between its marks, a `{ }` block of a style sheet, a `/* */` comment; inside HTML the style's
  blocks and the script's by their own grammars.
- **Symbols** (estimates; Fleet's rows unseen): a page's elements as tag rows (`<>`) named
  `tag#id.class`, nested as written, rows of the Symbols tool, one with an id found by Goto
  too, the crumb the tag's name alone (Fleet's, seen); a style sheet's rules by their selectors (the class badge), at-rules with a
  block by their head (`@media (min-width: 40em)`, the module badge; `@keyframes`, `@mixin`,
  `@function` the function badge), custom properties and dialect variables (the variable
  badge). Inside a page, a style's rules and a script's declarations stand under the `style`
  and `script` rows.
- **Comment marks**: HTML `<!-- -->`; CSS `/* */`; SCSS and Less `// ` and `/* */`; `jsonc`
  `// ` and `/* */`. `comment-line` and `comment-block` take the marks of the language the
  first selection starts in (a bare caret: its line's first char that is not white space), so
  Ctrl+/ inside a `<style>` writes `/* */` and inside a `<script>` `// `. **`comment-line` in a
  language with block marks alone now sets the line between them** (CSS, HTML, and with them
  Markdown, where the action did nothing before). Fleet does the same in CSS and HTML (seen);
  Markdown was not looked at.

## Rung 1: the three servers

All three come in one npm package, `vscode-langservers-extracted`, the one M11's ESLint row
installs. `Server::install_folder` gives rows with the same packages one folder under WEEP's
`servers/`, the first such row's: `servers/eslint/`. So "Install into WEEP's folder" on any of
the four brings the other three, and a machine that installed ESLint that way has them.

What each needed to work at all (each a field of its row, none a `match` on a name):

| Server | Needs | Why (seen) |
|---|---|---|
| HTML | `initializationOptions`: `provideFormatter`, `embeddedLanguages` css and javascript, `handledSchemas: ["file"]`. Sections `html`, `css`, `javascript`, each answered as an object | It asks for the three sections per file and throws on `null` ("Cannot read properties of null"), then reports nothing. It reads a `<style>` and a `<script>` itself (its own TypeScript for the script) |
| CSS | `provideFormatter`, `handledSchemas: ["file"]`. Sections `css`, `scss`, `less`, objects | The same failure on `null`. One server for the three languages, a section each |
| JSON | `provideFormatter`, `handledSchemaProtocols: ["file"]`. Its settings **pushed** (`Server::push_settings`): `workspace/didChangeConfiguration` with `{"json": …}` after `initialized` and at every change | It never asks for its settings. Without `provideFormatter` it advertises no formatting. Without `handledSchemaProtocols` it fetches `http:` and `https:` schemas itself |

All three advertise `textDocument/diagnostic` to every client and answer it only to one that
declared the capability, which WEEP does not (`weep_lsp::pull`): they publish their problems,
and the question the app asks of any server that advertises it comes back "Unhandled method",
which the app passes over (one wasted request per change; left).

What the common M7 surfaces then show with no further code: problems (the CSS in a `<style>`
and the JavaScript in a `<script>` included, from the HTML server), completion, hover,
`reformat-code` (`textDocument/formatting`; the HTML server formats the embedded languages
with the page), rename (a tag's pair, a custom property), go to declaration, usages,
highlights of the symbol under the caret, parameter info in a script.

### JSON schemas, and the network

Rule 4 of admission: nothing goes to the network unless a `weep.` key turns it on. The JSON
server reads `file:` schemas itself and has the JSON Schema drafts built in. Every other
address reaches WEEP as a `vscode/content` request, and `weep_lsp::schemas::decide` answers:

1. With **`weep.json.schemaDownload.enable`** on (default off; VS Code's key name under WEEP's
   prefix; read from the **user's own settings only**, review A10): fetched, one GET of the address with nothing of the file or the project in it,
   at most 8 MB in 10 s, off the main thread, and kept in `schemas/` in WEEP's config folder.
   A fetch that fails is answered from the kept copy when there is one.
2. With the key off: a copy kept from an earlier fetch answers.
3. Else, an address the row's own defaults associate with a file name is answered with the
   empty schema: no help and no complaint. The defaults associate `package.json`,
   `tsconfig.json` and `jsconfig.json` with their SchemaStore addresses, as VS Code's
   extensions do; `weep.json.schemas` replaces the list.
4. Else (a file's own `$schema`, the user's own association) the request is refused with
   "schema downloads are off (weep.json.schemaDownload.enable turns them on)", which the
   server shows as a warning on the file's first char. VS Code does the same.

So **`package.json` and `tsconfig.json` help costs the user one key**: with it on, their
schemas are fetched once and answer from the cache afterwards, also with the key off again.
Having it with no network at all would take shipping the two schema files in the binary
(SchemaStore's are Apache-2.0; 0.4 MB for `tsconfig`): not done, since WEEP ships no data of
the kind yet and the files age. A schema beside the file (`"$schema": "./x.schema.json"`) and
`weep.json.schemas` entries with a `file:` or relative `url` work with no key.

**What a workspace may not turn on** (review A10). A cloned repository's `.fleet/settings.json`
lays its keys over the user's for every server, so it could turn schema downloads on, or point
`weep.json.schemas` at any address. `weep_lsp::servers::USER_ONLY` names the values taken from
the user's settings alone: `weep.json.schemaDownload.enable`, `weep.json.schemas` (the
workspace's entries that name no `http:` or `https:` address are kept beside the user's) and
`weep.typescript.disableAutomaticTypeAcquisition` (type acquisition runs npm).
`servers::trusted` builds a server's settings with them, at its start and at every change.

A change of the key reaches the running server with its other settings (they are pushed
again). Whether it then asks again for a schema it was refused was not checked; turning Smart
Mode off and on starts it anew.

### What starts a server, and a missing one

- **Quiet.** A server the language does without (`Server::optional`, these three) starts
  only for a file inside the workspace (review A15): WEEP's own `settings.json`, opened by "Edit
  in settings.json", starts no JSON server and asks for no install. A server starts when a file
  of its language is opened in an editor with Smart Mode on, as every server does since M11 (`Workspace::ensure_servers` is called for an opened
  document), never because a file is present. A workspace with no HTML, CSS or JSON file open
  starts none of the three. The lane adds no tool, action, status item or Settings row.
- **A missing server is not an error for these three** (`Server::optional`). JSON files sit in
  projects of every language, and all three languages are read well without a server. So,
  against M11's rule for a missing server (an error notification each session, the lightning
  in its error state, a row in the card): the lightning stays as it is, the notification is
  information (same words, same "Install into WEEP's folder" link), and it shows **once on
  this machine** for the package (a line in `servers/missing-said`), again only after Smart
  Mode is turned on by hand. Opening a `.json`, then a `.css`, then an `.html` file says it
  once in all. A Rust user who opens one `.json` file is told once, ever.

## The app side: what the servers use that WEEP did not draw

Taken:

- **Colours** (`textDocument/documentColor`), asked of the first server on a file that says it
  answers, 250 ms after the last change. Fleet has no form or key for a swatch, so the form is
  WEEP's own and the least it could be: **the colour's text is underlined in the colour
  itself**, at a problem's underline's thickness and place (no new constant; a problem's
  underline on the same text lies over it). In the tui skin a straight stroke along the bottom
  of its cells, as an error's. It is the one place a colour that is no theme token is painted:
  the colour is the user's text, not chrome.
- **Links** (`textDocument/documentLink`): `go-to-declaration` (Ctrl+B, Ctrl+click) where the
  server has no declaration follows the link there: an `@import`ed file or an `href` opens in
  the editor (at the line a `#L12,5` fragment names), a web or mail address is handed to the
  system on that key only (as a link in the Markdown preview is), nothing else is opened.

Left, in the order they would be worth taking:

- **Closing a tag while typing** (`html/autoInsert`, which this version of the server has in
  place of the probe's `html/tag`; asked by hand it answered nothing at the place tried, so its
  exact trigger is still to find) and **linked editing** of a tag's two names
  (`textDocument/linkedEditingRange`, answered: held in the server test). Both need a hook on
  typed text that asks a server and edits beside the caret, which nothing has yet.
- **A colour picker and the colour's other spellings** (`textDocument/colorPresentation`).
- **Emmet** as a server (`@olrtg/emmet-language-server`): a fourth row on HTML and the style
  sheets; its completions would need merging with the other server's, and completion goes to
  the first server that answers it.
- **Folding ranges and selection ranges from the servers**: tree-sitter gives both.
- A Settings row for the schema key, and for the swatches (Settings rows are not shown by a
  language's presence yet, so a row would be unquiet).
- Asking a server that pushes its diagnostics no `textDocument/diagnostic`.
- Class and id links between HTML and CSS (the probe's Tier 2: an index of WEEP's own).

## Ids and keys

Fleet has none of these; all are WEEP's own (for `docs/weep-ids.md`).

| Id | Kind | Does |
|---|---|---|
| `weep.html.*` | settings, a prefix | The HTML server's `html` section (VS Code's keys: `weep.html.format.wrapLineLength`) |
| `weep.css.*`, `weep.scss.*`, `weep.less.*` | settings, prefixes | The CSS server's three sections (`weep.css.lint.unknownProperties`); `weep.css.*` is also the HTML server's `css` section |
| `weep.javascript.*` | settings, a prefix (M11's) | Now also the HTML server's `javascript` section |
| `weep.json.*` | settings, a prefix | The JSON server's `json` section over WEEP's defaults (`weep.json.format.enable`, `weep.json.validate.enable`) |
| `weep.json.schemas` | setting, a list | VS Code's `json.schemas`: `{"fileMatch": […], "url": …}` rows. Replaces WEEP's three default associations |
| `weep.json.schemaDownload.enable` | setting, bool, default `false` | Whether WEEP fetches a schema's `http:` or `https:` address for the JSON server. Off: nothing is fetched |
| `schemas/` in WEEP's config folder | file location | Fetched schemas, a file per address |
| `servers/missing-said` in WEEP's config folder | file | The package folders whose missing optional server was said once |

No action id was added. Fleet's `comment-line`, `comment-block`, `reformat-code` and
`go-to-declaration` carry the lane's behaviour.

## Estimates (for `docs/fleet-probe.md`)

| What | Value | Why |
|---|---|---|
| Which HTML and CSS node paints as which of Fleet's keys | "The four grammars", above | The keys and their colours are Fleet's; the assignment was compared with Fleet by eye only |
| The Symbols rows of a page and of a style sheet | above | Fleet's unseen |
| A colour's swatch | An underline in the colour, `problem_underline` thick, at its place | Fleet has no form |
| `comment-line` with block marks alone | The line set between the marks, after the indent, a space inside each | Fleet's form seen; its exact columns differ ("What was seen") |
| A schema fetch | 10 s, 8 MB | none measured |
| The refusal's words | "schema downloads are off (weep.json.schemaDownload.enable turns them on)" | WEEP's own |
| A missing optional server | Information, once on a machine | WEEP's own (the roadmap's quiet rule) |
| File icons | `<>` for HTML as Fleet's; a hash for CSS, SCSS and Less (WEEP's own outline drawings, `weep/file-html`, `weep/file-css`) | Fleet marks the style sheets with coloured braces and a swirl; gpui paints an icon in one colour, where braces would be JSON's |
| The layers' depth | 3 | a bound |

## The tui skin (for `docs/tui-skin.md`)

- `file_glyph`: `<` green for HTML, `#` blue for CSS, `#` red for SCSS, `#` yellow for Less (all
  ASCII, in the mono font).
- A colour's underline: a straight stroke along the bottom of its cells in the colour, drawn
  before a problem's stroke on the same cells.
- Nothing else is drawn by the lane.

## For the frameworks lane (Vue, Tailwind, Svelte, Astro)

**A single-file component is a host grammar.** To add one:

1. `weep-lang`: its row (grammar name, comment marks, servers).
2. `weep-syntax/src/lib.rs`: a `Language` variant, `LANGUAGES` one more, `Language::all`,
   `grammar()` in `structure.rs`, its `HighlightConfiguration` in `compile` (pass its injection
   query as the second query, as HTML's is, so the tests' reference follows it), an arm in
   `injections`. The exhaustive matches in `complete.rs` and `relations.rs` will ask for arms.
3. `layers::embeds`: its injection query. Everything else follows: colours, folds, brackets,
   comments, symbols, selections and the comment toggles read the layers.
4. `Language::from_injection`: any new name its attributes use (`lang="stylus"`, `pug`).

What the mechanism has and a component needs: a language named by an attribute
(`@injection.language`), a default overridden by a later pattern, layers inside layers (an
Astro frontmatter's TypeScript, a Vue `<template>`'s HTML holding nothing further), SCSS and
Less as layers (`<style lang="scss">`), and several ranges as one text
(`injection.combined`).

What it does not have yet:

- **Many small layers.** A layer is a tree and a query cursor of its own. A Vue template's
  `{{ }}` and directive values would be hundreds of JavaScript layers in a large component.
  `injection.combined` makes them one tree, which the JavaScript grammar reads poorly
  (expressions run together). Measure before choosing; a layer per expression parsed as an
  expression would need a grammar entry point tree-sitter does not give.
- **A host's highlight on the content node** shows through where the layer has no span; a
  host that paints the whole content (`(raw_text) @string`) would colour the gaps.
- **Offsets** (`#offset!`) and `injection.self` / `injection.parent` are not read.
- `complete-statement`, the gutter marks and run icons do not look into layers.
- **Servers per range.** A file goes to the servers of its own row. The HTML server handles
  its `<style>` and `<script>` itself, so no range was ever forwarded to another server; Vue's
  server asks its client to relay to a TypeScript server (the probe, `01-lang.md` 7.5), which
  is new work in `workspace/smart.rs`.

**Tailwind** is a server row added to `servers` of `html`, `css`, `scss`, `less` (and the
script languages) with Fleet's own key `tailwindcss.languageServerPath`; mark it
`needs_marker` on its configuration files. It answers `documentColor`: colours are asked of
the *first* server on a file that answers, so with the HTML or CSS server before it Tailwind's
class colours would not show. Merging several servers' colours (and their completions, where
Tailwind's and Emmet's must join the HTML server's) is the work there.

The CSS rows: one server row `css` on three language rows. A setting for one dialect is
`weep.scss.*` or `weep.less.*`.

## For the merger

- **`weep_lang::Server` has two new fields**, `push_settings` and `optional`. A server row
  another lane added needs both (`false`, `false`), as do test rows built by hand
  (`weep-lsp/src/servers.rs` has three, updated here).
- **`tsconfig.json` and `jsconfig.json` are now language `jsonc`**, not `json` (the JSON server
  takes comments by the id). Anything that asks `of_path(..).id == "json"` of them must take
  both. `present(["package.json"])` is still `["json"]`.
- **Lane `package`**: `package.json` now has a server (completion, hover, problems from the
  JSON server). If that lane completes or hovers in `package.json` itself, decide which lane
  answers (`completion_lane` in `workspace/smart.rs`); with the schema key off the JSON server
  offers nothing of substance there, so the manifest's own help should win.
- **Lane `format`**: `reformat-code` asks `textDocument/formatting` of the first server on the
  file that offers it; all three do (held in `web_markup.rs`). Nothing here runs on save.
  Prettier, where the project has it, should come before the servers' formatters for these
  languages too.
- `docs/weep-ids.md`, `docs/fleet-probe.md`, `docs/tui-skin.md`, `CLAUDE.md`'s layout and the
  roadmap's step 3 are not edited here; the tables above are written to be moved.
- No `web pack merge:` stand-in was needed.

## Hand-over: the state of the lane, and how to build and test it

Kept current while the lane is open; whoever continues starts here.

**Done**: everything in "What was built" above, tested as "Tested" and the server tests say,
and seen on a screen as "What was seen" says. Nothing is half done.

**Next, in the order it would be worth taking**: the "Left" list under "The app side"; then
the unmatched colours and the caret's step in "What was seen"; then the quiet check as a
process trace (below).

**Commands.** Nothing may write the real `~/.cargo`, `~/.config/weep`, `~/.npm` or `~/.cache`:
every run sets scratch folders. `S` is a scratch folder of your own.

```sh
export CARGO_HOME=$S/cargo-home            # a copy of ~/.cargo/registry and ~/.cargo/git, so the new grammar crates are fetched there
export XDG_CONFIG_HOME=$S/xdg/config XDG_DATA_HOME=$S/xdg/data XDG_CACHE_HOME=$S/xdg/cache
export npm_config_cache=$S/npm-cache WEEP_CONFIG_DIR=$S/weep-config

cargo test -p weep-lang -p weep-syntax -p weep-lsp        # library side; the server tests skip without the servers
# The server tests against the real servers: build outside nix-shell, run the binary inside
# (cargo inside `nix-shell -p` sees another compiler's variables and builds the C crates again).
cargo test -p weep-lsp --no-run                           # prints target/debug/deps/weep_lsp-<hash>
nix-shell -p vscode-langservers-extracted --run 'target/debug/deps/weep_lsp-<hash> web_markup::'
# The app (gpui's libraries come from the repository's shell.nix).
nix-shell shell.nix --run 'cargo check -p weep && cargo test -p weep'
nix-shell shell.nix --run 'cargo build --release -p weep'
# The scene: a fixture folder with index.html, style.css, theme.css, theme.scss, theme.less,
# package.json, data.json, data.schema.json, tsconfig.json (the scene's "about" says what each
# holds). One display number per run, a scratch of its own.
P="python3 tools/fleet-probe/xprobe.py --scratch $S/x --display 232"
nix-shell shell.nix --run "nix-shell -p vscode-langservers-extracted --run \"$P run tools/fleet-probe/scenes/web-markup.json weep $F $S/out\""
nix-shell shell.nix --run "$P run tools/fleet-probe/scenes/web-markup.json weep $F $S/out-missing"   # no servers: the one notification
nix-shell shell.nix --run "$P run tools/fleet-probe/scenes/web-markup.json fleet $F $S/out-fleet"    # Fleet, sandboxed and offline
```

## What was seen

**Fleet 1.48** (its sandbox on `xprobe.py`, display 231, offline, Smart Mode off, the scene's
fixture; by eye, not by pixel), 2026-12-08:

- Status bar names: "HTML", "CSS" (SCSS, Less and JSON shots taken, not read yet).
- File marks: a green `<>` for HTML, braces for the rest: orange for JSON, blue for CSS, violet
  for Less; a pink swirl for SCSS.
- Fleet colours a `<style>`'s CSS and a `<script>`'s JavaScript inside HTML by their own
  languages, without Smart Mode.
- HTML: tag names blue, their brackets dim, attribute names violet, values pink, a comment
  grey; `<!doctype` in the keyword green with `html` violet (WEEP paints the whole doctype as
  a bracket: not matched); `&amp;` in the text's colour (WEEP paints it `entityReference.html`:
  the key is Fleet's, where it uses it was not seen).
- CSS: an at-rule's word green, a string pink, selectors (class, id, tag, pseudo) violet, a
  property's name cyan, a custom property's name cyan where declared and blue inside `var()`,
  a value's word pink, a hex colour yellow, a function's name violet, a number with a unit
  yellow, a bare number inside a function violet (WEEP: `number.css`, yellow; not matched), a
  media feature's name violet.
- `comment-line`: inside a `<script>` `//`; inside a `<style>` and in a `.css` file the line is
  set between `/*` and `*/` (Fleet puts `/*` at column 0 and `*/` straight after the text); on
  a tag's line between `<!--` and `-->` after the indent. The caret then moves to the next
  line, which WEEP's does not (older than this lane, for every language: not looked into).
- The status bar's crumb: inside an element its tag name (`index.html / div`), inside a rule
  its selectors (`style.css / .card, #app > p:hover`; in a `<style>`, `index.html / .card`).
- Fleet marks problems in the fixture's page without Smart Mode (6 in its widget, an
  underline on the style's comment and in the script).

**WEEP** (`xprobe.py`, release build, scratch profile, the scene
`tools/fleet-probe/scenes/web-markup.json` on displays 232 and 233, 2026-12-08). Looked at:
the page as opened, the comment inside the style, the link followed, `package.json`, the page
in the tui skin, and the style sheet with no server on `PATH`. The scene's other shots were
taken and not looked at.

| What | Fleet skin | tui skin |
|---|---|---|
| A page's colours, with the style's CSS and the script's JavaScript by their own grammars | seen | seen |
| The file marks in the tree and on the tabs (`<>`, `#`, braces) | seen | seen (`<` green, `#` blue, yellow, red, `{` green) |
| The HTML server's problems in a page: the style's unknown property (warning, with its words after the line), the script's syntax error | seen | seen |
| A colour's underline in the colour (`red`, `#3366cc`, `rgb(…)`) | seen | seen |
| `comment-line` inside a `<style>`: `/* colr: red; */` after the indent; the crumb `.card` | seen | not looked at |
| `comment-line` inside a `<script>` and on a tag, `reformat-code` on the page | shots taken, not looked at | no |
| `go-to-declaration` on an `@import` opens the file | seen | no |
| `package.json`: the JSON server's "Value expected", and nothing about a schema | seen | no |
| The style sheet, SCSS, Less, `data.json` (a schema beside it), `tsconfig.json` (comments) with their servers | shots taken, not looked at | no |
| No server on `PATH`: the lightning stays blue, one notification counted on the bell after a JSON and then a CSS file were opened | seen (the bell's count; the toast itself not looked at) | no |
| The notification said once across launches, the install from its link, a schema fetched with the key on | not seen (the first is unit-tested; the fetch is tested against a server on this machine) | no |
| Completion, hover, rename, usages in the three languages | not seen in the app (asked of the real servers in `web_markup.rs`) | no |
| The Symbols tool's rows for a page and a style sheet | not seen | no |

Against Fleet, by eye: the style sheet's colours agree but a bare number inside a function;
the page's agree but the doctype and the entity; the script's differ as a `.js` file's do
(M11's grammar: a constant's name and a parameter are not coloured as Fleet's are).

**The quiet rule.** Seen: with no server installed nothing is started and nothing is said
until a file of the three languages is opened. Not done: a process trace on a Rust-only
fixture with the servers installed (the M11 way, `tools/fleet-probe/quiet.py`); by the code a
server is started only from `Workspace::ensure_servers` for an opened document's own
language.
