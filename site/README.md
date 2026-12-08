# weep.cc

The informational site and the manual for WEEP, built to static files.

```
npm install     # one dependency: marked
npm run build   # -> dist/weep
npm run serve   # build, then serve it on http://localhost:4321/
npm run watch   # the same, rebuilding on every change
```

From the repository root, `just site` and `just site-serve` do the same. On a Mac
without node, `nix-shell -p nodejs --run 'just site'`.

The build exits 1 if any internal link or in-page anchor does not resolve, so a
cross-reference into the manual cannot rot unnoticed.

## Why the builder is vendored

`build.mjs`, `lib/` and `shared/` are a copy of the builder in the `ragtux.com`
repository, by way of Scoria's `site/`, which also builds `ragtux.com`,
`lapstack.ragtux.com` and `scoria.cc`. They are kept **byte-identical on
purpose**, so a fix made on any side can be copied across whole rather than
merged, with two deliberate exceptions:

- `package.json` names this copy and defaults its scripts to the one site.
- `lib/highlight.mjs` highlights `weep` as a shell command, where Scoria's copy
  knows `scoria`.

Hence the slightly redundant `site/sites/weep/`.

## Layout

```
build.mjs              routes, assets, search index, sitemap, link check
lib/markdown.mjs       front matter, marked renderer (anchors, callouts, TOC)
lib/highlight.mjs      dependency-free highlighter (shell, rust, json, lua, toml)
lib/template.mjs       the page shell: top bar, sidebar, on-this-page, pager, footer
shared/                copied into /assets — site.css, site.js, Fira fonts
sites/weep/site.json   host, nav, sidebar order, footer, the CTA button
sites/weep/content/    the pages; .md is rendered, .html is passed through
sites/weep/assets/     logo.svg, favicon.svg, weep.css, weep.js and JetBrains Mono, over shared/
sites/weep/assets/img/app/  the README's screenshots, re-cut by `just site-media`
sites/weep/assets/mock.*    the landing page's window mockup: mock.css and mock.js by hand,
                       mock-icons.svg and mock-data.js made by `just site-mock`
dist/weep/             the output to deploy (gitignored)
```

A page at `content/docs/tools.md` is served at `/docs/tools/`. Front matter
takes `title`, `description`, `layout` (`doc` or `page`) and `noindex`; pages
under `/docs` default to the `doc` layout. The sidebar order lives in
`site.json`, and the prev/next pager follows it, so a new page has to be added
there to be reachable.

## The look

`shared/site.css` is the vendored stylesheet and is not edited here. Everything
that makes weep.cc look like itself is in `sites/weep/assets/weep.css`: the page
is drawn as the editor's own window in its Dark Purple theme, and kept plain.

- Islands. The page is the window's background and every block of content a
  rounded panel on it, 8 px apart with 8 px corners (the app's `ISLAND_RADIUS`),
  with no frames and no shadows. The manual is three of them: the sidebar, the
  page and its outline. The top bar and the footer sit on the window itself.
- The colours are the theme file's
  (`crates/weep/assets/themes/dark_purple.json`), each token commented with the
  key it is read from. The light theme is Fleet Light's greys with the same
  purples.
- The resize highlight. In a gap between two islands a 2 px line follows the
  pointer, brightest beside it and fading out along the gap, in the theme's
  `highlight.resize` colour. `assets/weep.js` (named in `site.json`'s
  `scripts`) only writes the pointer's place into `--px` and `--py`; the line
  is a gradient fixed to the viewport, painted by pseudo-elements of the
  islands. Without the script or a hovering pointer there is no line.
- One face, JetBrains Mono, for everything. Ligatures are off, so a file name
  keeps the characters typed.

The landing page's own blocks (`.hero-cols`, `.hero-words`, `.win` with its
`.tab`, `.pair`) are in the same file. The window mockup has its own, `mock.css`.

## The window mockup

The landing page's first figure is WEEP's window drawn in HTML with the macOS
toolbar, in place of a screenshot (which a reader without scripts still gets,
and which the manual's tools page keeps). It is a drawing, not the program:
`assets/mock.js` builds it into `#mock` and `assets/mock.css` paints it in Fleet
Dark, with the colours named by their theme keys and the sizes by the app's
constants (`crates/weep/src/theme.rs`), so a constant corrected there is
corrected here by hand. The toolbar's panel buttons, the gaps between islands
(with the resize highlight), the Files tree, tabs, the caret, Symbols, the Git
tool's check boxes and commit, and Search over the files shown all answer;
nothing is edited or saved.

`just site-mock` (`tools/site/make_mock.py`) cuts its two generated files out of
the repository: `mock-icons.svg`, a sprite of the app's own icons (WEEP's
drawings and the Apache-licensed expui ones, credited in the file), and
`mock-data.js`, the first lines of a few real source files. Run it again when
those files or icons change. The window is the one place the site sets text in
Inter, the app's interface face: `fonts/inter-*.woff2` are Latin subsets of the
TTFs the app bundles, with `LICENSE-Inter.txt` beside them.

The JetBrains Mono faces in `assets/fonts/` are subsets of the TTFs the app
bundles (`crates/weep/assets/fonts`), cut with `pyftsubset` to Latin, arrows,
box drawing and block elements; `LICENSE-JetBrainsMono.txt` ships beside them.

## The marks

`assets/logo.svg` is the logo, the 🥲 (U+1F972) from Google's Noto Emoji as
published, and `assets/favicon.svg` is its simplified form for small sizes. They
are copies of `emoji_u1f972.svg` and `logo-small.svg` in
`crates/weep/assets/icons/noto`, and `docs/img/marks/weep.svg`, the README's
mark, is a copy of the first. Both are Apache 2.0;
`assets/LICENSE-Noto-Emoji.txt` ships beside them and the legal page links to it.

## Deploying

`dist/weep` is plain static files. `404.html`, `robots.txt`, `sitemap.xml` and
`search-index.json` are generated; search is client-side against that index,
and there is no server. Serve it from the web root of weep.cc with the host
answering unknown paths with `404.html`.
