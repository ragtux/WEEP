# The web pack, step 7, the Astro lane

The Astro lane of step 7 (`docs/web/frameworks.md`: the owner's decisions, the facts each lane
stands on, what the base lane built). Built 2026-12-09 on Linux, in a worktree of its own beside
the Vue, Svelte and Tailwind lanes, from the base lane's merge (`bb8bb8b`). This is the lane's
record: what was built, the decisions taken, what was seen, what is left and what is out.

Sources: `@astrojs/language-server` 2.17.3 and `@astrojs/ts-plugin` 1.11.0 with `typescript`
6.0.3 (the base lane's scratch install), vtsls 0.3.0 (nixpkgs), Prettier 3.10.2 and
`prettier-plugin-astro` 1.1.2 (a scratch install, for formatting); every claim about a server
was seen by asking it, and `crates/weep-lsp/src/frameworks/astro.rs` holds each as a test. The
server's own code was read for when it speaks (its `nodeServer.js`, `languageServerPlugin.js`,
`utils.js`, `importPackage.js`; MIT). Fleet has nothing of Astro (no theme key, action, setting
or run type), so every colour below is WEEP's reading, listed in `docs/fleet-probe.md`, "The
Astro lane".

## What was built, and where

| Where | What |
|---|---|
| `crates/weep-syntax/src/astro.rs` | The highlight query on Fleet's keys and the injection query (below) |
| `crates/weep-syntax/src/layers.rs` (shared) | `(#set! weep.fragment)`, WEEP's own injection property: a layer of pieces of an expression in the host's markup. `Layer::is_fragment` |
| `crates/weep-syntax/src/structure.rs` (shared) | A fragment's syntax errors and problems are not said; `language_at` passes a fragment over (a comment toggle there takes the markup's marks). Astro's frontmatter folds between its fences |
| `crates/weep-syntax/src/markup.rs` (shared) | The page's symbols go into an expression (`html_interpolation`) for the elements inside it; HTML has no such node |
| `crates/weep-syntax/tests/astro.rs`, `tests/trees.rs`, `tests/components.rs` | The colours, layers, fragments, folds and symbols; Astro in the random-edit test (incremental trees and layers against fresh parses) and in the highlight-reference test (the tree's spans against tree-sitter-highlight's own walk) |
| `crates/weep-lang/src/lib.rs` (shared), `table.rs` | `Reworded` and `Server::messages`: a server's `window/showMessage` said in WEEP's words once a session, or dropped. `ASTRO_MESSAGES` on Astro's row |
| `crates/weep/src/workspace/smart/frameworks.rs`, `smart.rs` (shared, three lines) | `server_message`: a message its row rewords, said once a session by row and message; any other as before |
| `crates/weep/src/editor/smart.rs` (shared) | The completion popup matches each item against the text its own edit replaces (below, "Completion in an expression") |
| `crates/weep-lsp/src/frameworks/astro.rs` | Six tests against the real servers |
| `tools/fleet-probe/scenes/web-astro.json`, `web-astro-bare.json` | The scenes of "What was seen" |

## The colours

On Fleet's keys, after HTML's (`markup::HTML_HIGHLIGHTS`, less its entity line: the grammar has
no entity node). Later patterns win:

- a component's tag (a capital or a dot: `<Card>`, `<UI.Button>`) paints `identifier.type`, as
  a component in a TSX file does in WEEP; a custom element (`<my-el>`) stays
  `tagName.custom.html`;
- a directive (`client:load`, `server:defer`, `set:html`, `is:inline`, `class:list`,
  `define:vars`, `transition:name`) paints `metadata`, the key of an instruction to the compiler
  (Rust's attributes, decorators); an attribute with another colon (`xlink:href`) stays
  `attributeName.html`;
- the frontmatter's fences and every brace `punctuation`; a template literal value
  (`` title=`x${y}` ``) `attributeValue.html`, then TSX's colours over it.

## The layers

| Range | Language |
|---|---|
| The frontmatter between its fences | TypeScript (the base lane's) |
| A `<script>` | TypeScript (Astro processes it as such); JavaScript with `is:inline` (Astro leaves it as written); the language its `type` names otherwise (`module` JavaScript, `application/ld+json` JSON; an unknown type no layer) |
| A `<style>` | CSS, or the language its `lang` names (the base lane's) |
| An expression's own text, in the markup (`{…}`), as an attribute's value (`attr={…}`, `{...spread}`) or a template literal value | TSX, as fragments |

**An expression is TSX pieces around the elements in it.** The grammar parses
`{items.map((i) => <li>{i}</li>)}` as an `html_interpolation` holding the text
`items.map((i) => `, an element, and the text `)`; the element is HTML's nodes again, with its
own `{i}`. Each piece of text is a TSX layer of its own and the elements stay the host's, so the
markup inside an expression paints as the markup outside it, and a `<br>` or an unquoted
attribute value there (good Astro, bad JSX) breaks nothing. A piece is no whole program
(`items.map((i) => ` lacks its body): such a layer is marked `weep.fragment`, its syntax errors
are not said (Astro's server says what is wrong in an expression, from the whole component), and
a call an element cuts in two paints its name as a field rather than a call. Two other forms
were weighed: the whole `{…}` as one TSX layer with its elements inside (JSX's colours on the
markup in an expression, nested expressions twice, JSX's errors on Astro's void elements), and
every expression of the page as one combined layer (tree-sitter joins tokens across the gaps,
`{a}{b}` read as `ab`).

**Decision 9's measurement** (the release build, `astro_cost`, a scratch example not kept: a page
of `<section>` blocks of eight lines, each with six expressions, two of them holding elements,
against the same page with every expression written as plain text; the best of five runs):

| Page | Layers | Parse | A keystroke in an expression, reparsed | 60 rows highlighted |
|---|---|---|---|---|
| 407 lines, no expressions | 1 | 2.0 ms (host alone 1.4) | 0.56 ms | 0.16 ms |
| 407 lines, 400 expressions' pieces | 401 | 4.4 ms (host alone 1.5) | 2.5 ms | 0.48 ms |
| 3 207 lines, no expressions | 1 | 16.0 ms (host alone 11.6) | 10.2 ms | 0.16 ms |
| 3 207 lines, 3 200 pieces | 3 201 | 36.8 ms (host alone 12.1) | 23.1 ms | 0.49 ms |

Some 7 µs a piece to parse and 4 µs to parse again; the view's highlighting stays under half a
millisecond (the 60 rows hold 650 spans with the pieces, 373 without). Parsing is off the thread
that draws (`document.rs`), so a 3 000-line page costs a later colour, not a stall. A lookup of
the old layers in place of `layers::parse`'s linear search was tried and gained under 2 ms at
3 200 layers, so the search was kept. **Decided: layers**, for Astro. The server's semantic
tokens (`semanticTokensProvider` is in its capabilities) lie over them where Smart Mode is on;
the layers are what an expression looks like with Smart Mode off and before the server answers,
and what folds, matches brackets and selects by.

## Folds and symbols

Astro's frontmatter folds from its first fence to its second; an expression over several rows
folds by its braces (the bracket rule); elements, scripts, styles and comments as HTML's. The
Symbols tool lists the frontmatter's declarations (its TypeScript layer's), the elements as
HTML's rows (`h1.big`, `li#row`, a component by its tag), those inside an expression too, a
script's and a style's own.

## The server

- **The tsdk** (`initializationOptions.typescript.tsdk`, the base lane's `Tsdk::InitOption`):
  the project's `node_modules/typescript/lib` where it holds `typescript.js` or
  `tsserverlibrary.js` (TypeScript 6 or older), else the one beside the server's program, else
  WEEP's folder for the row; none at all: the server is not started and the base lane's
  "Astro needs TypeScript 6 or older: …" is said once a session. Tested against the real server
  with the project's TypeScript linked in, and with a TypeScript 7 folder (`tsc.js` alone),
  where the server's own was taken and completion worked.
- **`@astrojs/ts-plugin` in vtsls** (the base lane's `ts_plugin`): tested against the real
  vtsls. Without it a `.ts` file importing a component has TypeScript's 2307 ("Cannot find
  module"); with it the import resolves, go to definition on the imported name lands in the
  component, and a rename in a `.ts` file (`export const greeting`) edits the `.astro` page that
  imports it. From the page, Astro's server renames as TypeScript renames an import: the page's
  name changes and the module's stays (`{ greeting as hello }`).
- **The server against the real one**, in the frontmatter, the markup and a `<script>`:
  completion in an expression (`title.toLower…`) and in a script (`count.toFix…`); hover in the
  frontmatter (`const title: string`) and in an expression; definition of an imported
  component from its import and from its tag; the type errors of all three parts pushed as
  diagnostics. A project without Astro installed (a bare `package.json`) answers all of this:
  the server falls back on its own Astro types and says nothing.
- **Its warnings** (`window/showMessage`, read in its code and seen):
  - "Couldn't find Astro in workspace …" comes at every start of the server (one per root,
    again at each Smart Mode toggle) where `package.json` names `astro` (or an `astro.config.*`
    is there) and it is not installed; a project that does not use Astro never hears it;
  - "Couldn't load `prettier` or `prettier-plugin-astro` …" comes only when the server is asked
    to format and cannot (its own Prettier has no Astro plugin beside it: the install line does
    not include one);
  - "Failed to load Prettier config" carries the user's configuration's error.

  The first two **are said in WEEP's words, once a session** (`Server::messages`): both name
  something true the user can act on (types are missing; the reformat did nothing), but the
  server's words repeat at every start and root and ask to "restart the language server", which
  WEEP does by itself when the project changes. WEEP's: "Astro is in package.json but not
  installed: its types are missing until the project's packages are installed (npm install)" and "Astro's formatter needs Prettier and its Astro plugin in the
  project: npm install --save-dev prettier prettier-plugin-astro". The third is passed on as it
  comes. The real server's two texts are held against the row's patterns by a test, so a change
  of wording upstream shows.
- **`contentIntellisense`** stays off (the row's `initializationOptions`): the server then reads
  no `.astro/collections/` and runs no YAML service on content entries. WEEP gives the server
  `.astro` files only, never Markdown, so the YAML path is unreachable from WEEP anyway.
- **Volar's http(s) reading** (decision 3), checked against the real server: with
  `contentIntellisense` turned on for the test and a content entry whose frontmatter names its
  schema by YAML's modeline (`# yaml-language-server: $schema=http://127.0.0.1:<port>/…`), a
  listener at that address saw no request under WEEP's settings (the `http` section's dead
  proxy), and saw the read once the user's own `weep.json.schemaDownload.enable` was on. One
  race was read in Volar's code: the proxy is set when the server's answer to its `http`
  configuration request arrives after `initialized`; a read before that would go out directly.
  The lane recorded it, as WEEP sends Astro's server no content entry; the review fixed it for
  Vue's and Astro's servers alike (a Vue component's `<i18n lang="json">` block with an
  `http:` `$schema` is read on its first open): request-light 0.7.0 reads `HTTP_PROXY`,
  `HTTPS_PROXY` and their lower-case forms while it has no proxy of its own (and no
  `NO_PROXY`), so the server's process gets the section's proxy there too
  (`ServerCommand::set_proxy_env`, `docs/web/frameworks.md`, decision 3).
  `volars_http_reading_before_its_settings_goes_to_the_dead_proxy` opens the entry with the
  section never answered: no read with the variables, a read without them (the control).

## Formatting

Reformat Code on an `.astro` file (`workspace/smart/format.rs`, `weep_format::plan`; decision 4
puts `.astro` in Prettier's default glob):

- **Prettier in the project, its Astro plugin configured** (`.prettierrc` naming
  `prettier-plugin-astro`, as Astro's documentation sets it up): the project's Prettier formats
  the file with the plugin, standing in for the server (decision 5). Seen.
- **Prettier in the project, the plugin missing or not configured**: Prettier 3 loads plugins
  only from its configuration (or `--plugin`), so it answers "No parser could be inferred for
  file …" (exit 2): said once for the file, the text left as it was. Checked on the command
  line; nothing harmful.
- **No Prettier in the project**: the server's formatter is asked; its Prettier has no Astro
  plugin, so it answers `null` and its warning comes, said once in WEEP's words. Seen.

## Completion in an expression

Seen on screen before it was fixed: typing `{title.to` in the markup showed Emmet's
`{title.to}` alone, though the server's answer held TypeScript's `toString`, `toLowerCase` and
the rest. The popup took the word's start from the earliest of the items' edits (Emmet's begins
at the brace) and matched every item against `{title.to`, which no method's name matches. Each
item is now matched against the text its own edit replaces (`refilter_completions` in
`editor/smart.rs`, shared: any server mixing items with edits from different starts gains, Vue's
and Svelte's templates where Emmet answers too); the popup's start is still the earliest. Seen
after the fix (below).

One server behaviour found on the way: asked for completion inside an expression with no
`context` at all, Astro's server never answers (seen at `{title.}`); with a context (WEEP always
sends one, `Invoked` or the trigger character) it answers at once.

## What was seen

On Linux under `tools/fleet-probe/xprobe.py` (Xvfb displays 255 to 257, scale 2), 2026-12-09,
the lane's release build, a scratch `HOME`, XDG folders, npm cache and `CARGO_HOME`, vtsls and
`astro-ls` (the scratch install) alone on top of `PATH`. Scenes `web-astro.json` (the fixture:
`package.json` naming `astro`, not installed, and Prettier 3.10.2 with `prettier-plugin-astro`
1.1.2 installed and named in `.prettierrc`) and `web-astro-bare.json` (a bare `package.json`).
The screenshots were kept outside the repository.

| Surface | Fleet skin | tui skin |
|---|---|---|
| The page: frontmatter as TypeScript, components (`Card`) as types, `client:load` and `class:list` as metadata, the expressions' pieces as TSX around the markup's elements, a template literal value, the inline comment, the script as TypeScript, the SCSS style with its colour underlined (the server's) | Seen | Seen |
| No syntax error on a page full of expressions; a type error in an expression underlined with the server's message (`Property 'to' does not exist on type 'string'`) | Seen | Not seen |
| Completion inside `{title.}` after the dot and after `to`: TypeScript's methods (`toString`, `toLowerCase`, `toUpperCase`, …) beside Emmet's row | Seen (after the fix) | Not seen |
| Reformat Code: the project's Prettier with the plugin (the frontmatter's quotes, the `<h1>`'s children and the messy `<div>` laid out, the SCSS rule opened) | Seen | Seen (the result) |
| The missing Astro said once in WEEP's words (the Notifications popup: one row, "Astro"'s warning) | Seen | Not seen |
| No Prettier in the project: Reformat Code twice, the text unchanged, "Astro's formatter needs Prettier and its Astro plugin in the project: npm install --save-dev prettier prettier-plugin-astro" once in the popup | Seen | Not seen |

The quiet rule: nothing of the lane starts a process. The messages, the layers and the
completion fix act only on what a running server or an open `.astro` file gives, so the base
lane's quiet check (`docs/web/frameworks.md`, "The quiet rule") stands as it was and was not run
again.

## Left

- When the project has `prettier-plugin-astro` installed but not named in its Prettier
  configuration, WEEP's Prettier step fails where Astro's server would have formatted (it adds
  the plugin itself). Handing such a file to the server, or passing `--plugin`, would be a rule
  of the formatter's (step 2's), not Astro's.
- Fleet's colours for a component file were not compared (Fleet has no Astro); the readings are
  in `docs/fleet-probe.md`.

## Out

- `astro check` (decision 10), content collections' IntelliSense (`contentIntellisense`), the
  Markdown and MDX files Astro's server could also read.
