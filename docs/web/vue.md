# The web pack, step 7, the Vue lane

The Vue lane of step 7 (`docs/web/frameworks.md`): a Vue component's colours as Fleet paints
them, decision 9 (the template's expressions as layers or not), and the hybrid mode of
`@vue/language-server` 3.4.1 beside vtsls 0.3.0 with `@vue/typescript-plugin` 3.4.1, driven
against the real servers. Built 2026-12-09 on the base lane's work (bb8bb8b), in a worktree of
its own beside the Tailwind, Svelte and Astro lanes.

## What was built, and where

| Where | What |
|---|---|
| `crates/weep-syntax/src/vue.rs` | The template's highlight query on Fleet's keys as measured (below); a directive's value is a TypeScript layer of its own marked `weep.fragment` |
| `crates/weep-syntax/src/layers.rs`, `structure.rs` (shared) | `(#set! weep.fragment)`: a layer that is a piece of a template, its syntax errors no problems (the coordinator unified Svelte's and Astro's properties under this name; the Vue lane's is the same). A layer no edit reached, whose ranges come back the same and whose tree has no error, is kept without a parse (`Layer::touched`); the old layers are looked up by language, depth and ranges in a map, not searched |
| `crates/weep-syntax/tests/vue.rs` | The colours (each against Fleet's sample), the layers and their errors, typing in a value; decision 9's measurement (`template_expressions_cost`, ignored) |
| `crates/weep-syntax/tests/trees.rs` (shared), `components.rs` | Vue in the random-edit test (6 seeds × 250 edits and one from empty); `components.rs`' Vue case counts the directive layers |
| `crates/weep-lsp/src/frameworks/vue.rs` | Six tests against the real servers (below; the sixth, decision 3's race, the review's) |
| `crates/weep-lsp/src/pull.rs` (shared) | `pull::pulls(client)`: a server pulled for diagnostics when it advertises them *or registered them since*; Vue's server registers `textDocument/diagnostic` after the handshake and was never asked |
| `crates/weep/src/workspace/smart.rs` (shared) | Find usages asks every server on the file that answers `textDocument/references` (`answering_all`) and lays their answers together, one place two servers name listed once (`usage_files_of`, each location in its own server's encoding). Since the review every server is waited for (`Patient`, below). No framework's name in it. The pull check goes through `pull::pulls` |
| `tools/fleet-probe/scenes/web-vue.json` | The lane's WEEP scene |

No new action id, settings key or constant: the wait is the code actions' and the colours are
measured. `docs/fleet-probe.md`, "The Vue lane: a component's colours measured", records them.

## Colours against Fleet

Fleet 1.48 in Preview colours a component with its own Vue plugin. Measured under `xprobe.py`
(display 240, scale 2) on this component, with WEEP on the same file (display 242, no server),
30 tokens sampled in both shots:

```vue
<template>
  <div class="card" :class="{ active: count > 1 }">
    <!-- the counter -->
    <MyButton :label="title" @click.stop="add(1)" />
    <p v-if="count > 2">{{ count * 2 }} &amp; more</p>
    <ul>
      <li v-for="(item, i) in items" :key="item.id">{{ i }}: {{ item.name }}</li>
    </ul>
    <input v-model.trim="title" v-bind:[attr]="value" />
    <template #footer="{ close }"><a href="/x" @click="close()">Close</a></template>
  </div>
</template>
```

- A directive (`v-if`, `:label`, `@click.stop`, `#footer`, `v-model.trim`, the dynamic `[attr]`):
  its name, argument, `@`, `#` and modifiers `attributeName.html`; the `:` text.
- A directive's value: its quotes `attributeValue.html`, its text in the script's colours
  (`add` and `close` as calls, `1` a number, `in` a keyword, names as text). In WEEP the value is
  a TypeScript layer (below).
- An interpolation: `{{ }}` and the whole text inside as plain text: Fleet colours none of
  `{{ count * 2 }}` in Preview. WEEP paints the braces `punctuation` (the same colour) and makes
  no layer of the text. With Smart Mode on, vtsls' semantic tokens colour its names.
- A component's tag (`MyButton`) is `tagName.html`, as an element's.
- 28 of the 30 boxes are the same colour in both. The two that differ: `v-bind` of
  `v-bind:[attr]` is green (`metadata`) in Fleet, one sample whose rule is not known, so it is
  not followed; `&amp;` is `entityReference.html` in Fleet and text in WEEP, as Vue's grammar
  has no entity node in a template.

## Decision 9: layers, measured

A directive's value as TypeScript is either a layer per value, one combined layer of all of
them, or nothing (the servers' semantic tokens alone). Measured with `tests/vue.rs`'
`template_expressions_cost` (`cargo test --release -p weep-syntax --test vue -- --ignored
--nocapture`), a generated component of the usual kind: a `<script setup lang="ts">`, sections
dense with `v-for`, `:class` objects, `@click` handlers, `v-if`, `v-model`, slots and `{{ }}`,
a SCSS style; the best of 7 runs, release build, this machine.

| Component | Variant | Layers | Parse | A key typed in a value | A newline in the template | 60 rows' colours |
|---|---|---|---|---|---|---|
| 1 034 lines, 63 KB | none (the base) | 2 | 10.1 ms | 3.0 ms | 3.0 ms | 0.41 ms |
| | values and `{{ }}`, a layer each | 1 702 | 18.5 ms | 9.4 ms | 9.4 ms | 1.69 ms |
| | the same, combined (one layer per pattern) | 4 | 59.5 ms | 53.1 ms | 52.2 ms | 3.83 ms |
| | values, a layer each, untouched ones kept (chosen) | 1 302 | 16.9 ms | 3.7 ms | 3.7 ms | 1.41 ms |
| 3 134 lines, 228 KB | none | 2 | 33.9 ms | 10.5 ms | 10.7 ms | 0.42 ms |
| | values and `{{ }}`, a layer each | 6 802 | 76.2 ms | 59.4 ms | 59.9 ms | 1.74 ms |
| | combined | 4 | 323.9 ms | 297.4 ms | 298.8 ms | 9.07 ms |
| | values, a layer each, untouched ones kept (chosen) | 5 202 | 66.4 ms | 22.4 ms | 22.0 ms | 1.51 ms |

**Decided: a layer per directive value; no layer for `{{ }}`.**

- One combined layer is the slowest by far: any keystroke changes its ranges, so it is parsed
  whole, and the values run together into one text (`a` and `b` of `:x="a" :y="b"` become
  `ab`), so its colours are wrong besides.
- Many small layers cost 0.7 ms more a keystroke on a large component once a layer no edit
  reached is kept as it is (before that change: 6.4 ms more). A parse runs off the main thread.
- The servers' semantic tokens alone would leave the values uncoloured without Smart Mode, and
  Fleet colours them in Preview.
- `{{ }}` is no layer because Fleet colours none of it (above); that also leaves out a quarter of
  the layers.
- A value is not always a TypeScript program (`item of items`, `{ 'a-b': c }` read as a block),
  so the layers are `weep.fragment`: their syntax errors are no problems; Vue's server and vtsls
  say what is wrong. Always TypeScript, also in a JavaScript component: near enough for an
  expression.
- `tests/trees.rs`' highlight reference (tree-sitter-highlight) leaves Vue out: where a host
  capture (HTML's `attribute_value`) starts on the first byte of a layer, it paints the layer's
  first token in the host's colour and the gap after it in the token's. WEEP's spans lay the
  layer over the host there too; `tests/vue.rs` holds those colours. Kept untouched layers whose
  tree had an error once came out otherwise than a fresh parse (Vue round 46): such a tree is
  parsed again, so the random-edit test holds every round.

## The servers (hybrid mode)

All against the real servers in `crates/weep-lsp/src/frameworks/vue.rs` (the commands below),
the relay run by hand as the app runs it, on a project whose `node_modules` holds `vue` 3.5.47
(linked): without `vue` installed every name of a template is `any`, which the base lane's test
did not notice.

| What | Who answers | Test |
|---|---|---|
| Hover, definition in `<script setup lang="ts">` | vtsls through the plugin | `the_vue_server_asks_the_type_server_through_the_client` |
| Hover, definition in `{{ }}` (`count: number`, to the script's line) | vtsls; the Vue server's hover is `null` there, so the app's turn order (vtsls first in the row) is right | the same |
| A component's tag: definition | vtsls, to `MyButton.vue` | the same |
| Template names (`<My` → `MyButton`, HTML's elements) | the Vue server, asking vtsls through the relay (`_vue:getComponentNames`, `_vue:getElementNames`) | the same |
| An expression's completion in the template (`{{ cou` → `count`) | vtsls | the same |
| A directive's completion (`<div v-` → `v-if`, `v-for`, …) | the Vue server | `directives_are_the_vue_servers_and_both_servers_say_whats_wrong` |
| The template's types (`nope` does not exist) | vtsls, published | the same |
| The template compiler's errors (`v-else` without `v-if`, "Legal directive name was expected") | the Vue server, **pulled**: it registers `textDocument/diagnostic` after the handshake and advertises nothing, so the app never asked it before `pull::pulls` | the same |
| References and rename across `.vue` and `.ts` (`useCount` from `store.ts`: `App.vue`, `main.ts`, `store.ts`) | vtsls | `references_and_rename_cross_vue_and_ts_files` |
| References of a scoped style's class, of a component's tag | vtsls (the class's `.card` and the template's `class="card"`; the import and the tag) | the same |
| References anywhere | the Vue server: `[]` every time | the same |
| The plugin given by a settings change after vtsls started (a `.ts` file first, the component later, `didChangeConfiguration` sent whole) | loaded: hover in the component's script and the relay's answers work | `the_plugin_given_after_vtsls_started_is_loaded` |
| A Vue 2.7 component (Options API, `defineComponent`) | below | `a_vue_2_component` |

**Merging.** The base lane asked hover and declaration in turn and gathered completion. The plan
wanted references as a union; with 3.4.1 the Vue server answers none, so vtsls' list is the
union, but find usages now asks every server that says it answers and lays the answers together
(general: nothing of Vue in it), so a server that does answer is not lost. Rename stays with the
first server that answers (two servers' edits are not merged); here that is vtsls, which renames
across both kinds of file.

**Diagnostics laid together.** On screen (`web-vue.json`) the component shows 2 problems for its
2 faults (`v-else`, `nope`) and 3 once ` v-` is typed: the compiler's `v-else` error reached the
screen before the pull was fixed too (vtsls' plugin reports it), and after the fix, with the
Vue server's pulled list holding it as well, it still shows once.

**Quieting.** With vue-language-server on `PATH` and no vtsls (`novtsls` run below), opening two
components said "TypeScript was not found …" (the TypeScript server's own missing notification)
and Vue's refusal once; the notifications' count stayed 2 after the second component. Nothing
else started.

### Vue 2

`@vue/language-server` 3 reads the project's `vue` version; a 2.7 project (2.7.16 installed,
`WEEP_TEST_VUE2_NODE_MODULES`) is served: no error, no refusal, no message; the template's
expressions are typed from the component's options (`message: string` in `{{ message }}`) and
its elements completed. The components the `components` option registers are not among the
names offered for `<My` (seen with `defineComponent` and without). Vue 2.6 and older (no
`vue/compiler-sfc` of their own) were not tried; Vue's tooling dropped them with 2.x's end of
life. WEEP says nothing about a Vue 2 project: what the servers give is what shows.

## What was seen

On Linux under `tools/fleet-probe/xprobe.py`, scale 2, 2026-12-09, the release build of this
lane, scratch `HOME`, XDG cache and npm cache; vtsls 0.3.0 from nixpkgs and
`@vue/language-server` 3.4.1 on `PATH`. The fixture: `package.json` (`vue` ^3.5), `tsconfig.json`,
`.gitignore` (`node_modules`), `node_modules` linked to a scratch install of `vue` 3.5.47,
`@vue/language-server` 3.4.1 and `typescript` 6, `src/App.vue` (the component above with
`useCount` from `store.ts`, a `v-else` without its `v-if` and an unknown `nope`),
`src/MyButton.vue`, `src/store.ts`, `src/main.ts`.

| Surface | Fleet skin | tui skin |
|---|---|---|
| The component's colours, the same as Fleet's (above) | Seen (displays 240 and 242, `fleet-vue` scene in the lane's scratch folder) | Seen |
| The template's problems inline (`v-else` from the compiler) and counted (`nope`) | Seen | Seen |
| Show Documentation on `count` in `{{ }}`: `(property) count: number` | Seen | Not seen |
| The template's completion of `<My`: `MyButton` first, then vtsls' names | Seen | Seen |
| A directive's completion of ` v-` | Seen | Not seen |
| Find usages of `useCount` from the component: "5 in 3 files" (`App.vue`, `main.ts`, `store.ts`) | Seen | Not seen |
| Vue's server without vtsls: said once | Seen | Not seen |

## The review (2026-12-09)

- **Find usages while vtsls is slow.** The lane's gathering waited 1.5 s and then handed over
  what had arrived: the Vue server's `[]` came at once, vtsls (loading its project) later, so
  WEEP said "No usages found" and dropped vtsls' list. Now every server asked is waited for, up
  to 20 s (`ASKED_WAIT`); once 1.5 s is over what was found is shown and each later answer that
  finds something grows the open list (`UsagesPanel::set_files`, the selection kept on its
  usage); "No usages found" is said only when every server answered, and "TypeScript did not
  answer" (the row's name) when given up with nothing found. Completion and code actions
  gathered from several servers no longer take an empty early answer for the whole: at 1.5 s
  what arrived goes only if something in it was found, else the first answer that finds
  something or all once all are in. Held as plain functions (`Patient`, `Gather`).
  **Seen** under `xprobe.py` (displays 275 and 276, scale 2, the release build, scratch
  `HOME`, XDG folders and npm cache; this lane's fixture above; vtsls behind a relay of the
  review's scratch folder that holds its `textDocument/references` answers back): Ctrl+U on
  `useCount` in `App.vue` with vtsls held 6 s showed nothing at 1 and 3 s (no "No usages
  found") and "Usages 5 in 3 files" (`App.vue`, `main.ts`, `store.ts`) at 9 s; held 40 s, the
  notification "Usages of useCount: TypeScript did not answer" at 20 s.
- **vtsls installed on the click, Vue's server never started.** The refusal (decision 7) went
  into the set of missing servers, which an install clears only for the rows it brought. It
  now waits in a set of its own (`FrameworkState::waiting`), cleared when a TypeScript server
  that loads plugins starts; the open documents are then offered to the servers again.
- **The relay when vtsls exits.** A `tsserver/request` in flight is answered `null` to Vue's
  server (`Pending::relayed`, `replies_when_gone`), as references, completion and code actions
  are answered empty to their gathering.
- **Decision 3's race**: the proxy also in the server's environment
  (`docs/web/frameworks.md`, decision 3); `a_components_http_schema_goes_to_the_dead_proxy_from_the_first_open`
  opens a component whose `<i18n lang="json">` block names an `http:` `$schema` and hovers in
  it at once: no read with WEEP's settings, answered or not; a read without the variables (the
  control) and with the user's downloads on.
- **Plugin settings**: `weep.vtsls.tsserver.globalPlugins`, `weep.typescript.tsdk` and the
  other keys choosing what tsserver loads are the user's own only; WEEP's plugin goes after
  the user's own entries.
- **Layers in maps.** `layers::find` looked up the injection of each node, and a combined
  pattern's of each language, by searching all found so far; now in maps keyed as the
  comparisons were. `template_expressions_cost`, release build, best of 7, three runs each:

| Component | | Parse | A key typed in a value | A newline in the template |
|---|---|---|---|---|
| 1 034 lines, 1 302 layers | before | 17.2–17.3 ms | 3.8–3.9 ms | 3.8–4.0 ms |
| | after | 16.6 ms | 3.5 ms | 3.5 ms |
| 3 134 lines, 5 202 layers | before | 68.2–69.0 ms | 22.7–23.4 ms | 23.2–23.6 ms |
| | after | 61.2–62.1 ms | 16.9–17.0 ms | 17.2–17.4 ms |

## Tests

```
cargo test -p weep-syntax                                     # vue.rs, components.rs, trees.rs
cargo test --release -p weep-syntax --test vue -- --ignored --nocapture   # decision 9's numbers
cargo test -p weep-lsp --no-run      # then, inside nix-shell -p vtsls, with a scratch HOME,
                                     # XDG folders and npm cache:
WEEP_TEST_NODE_MODULES=<scratch>/node_modules \       # @vue/language-server, typescript@6, vue@3
WEEP_TEST_VUE2_NODE_MODULES=<scratch2>/node_modules \ # vue@2.7
  target/debug/deps/weep_lsp-<hash> frameworks::vue --test-threads=1
```

Each Vue test skips with a message without vtsls, the Vue server or `vue` in the named
`node_modules` (the Vue 2 test without `WEEP_TEST_VUE2_NODE_MODULES`). The six take about 90 s.
Nothing was written to the scratch homes.

## Left, and out

- Left: the `v-bind` green and the template's entities (above); `<template lang="pug">` (no
  layer, no grammar); the vtsls names among the template's completion of a tag (`vModelDynamic`,
  `summary`…): vtsls answers at a tag's place too and the base lane's gathering shows both
  servers' items; the components of a Vue 2 `components` option.
- Out: Vue 2.6 and older; Nuxt's auto-imports beyond what the servers do; `vue-tsc`
  (decision 10).
