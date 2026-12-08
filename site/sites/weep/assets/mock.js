// The window mockup on the landing page: WEEP's window drawn in HTML and made to
// answer a little. Built into #mock from mock-data.js (real files of the
// repository) and mock-icons.svg, both made by tools/site/make_mock.py; the
// drawing is mock.css. What answers: the toolbar's panel buttons, the gaps
// between islands, the Files tree, the editor's tabs and caret, Symbols, the
// Git tool's check boxes and commit, and Search over the files shown. Nothing
// is edited, saved or sent anywhere.
(() => {
  const root = document.getElementById('mock');
  const data = window.WEEP_MOCK;
  if (!root || !data) return;
  const SPRITE = (document.currentScript?.src || '/assets/mock.js').replace(/mock\.js.*$/, 'mock-icons.svg');
  const SVG = 'http://www.w3.org/2000/svg';

  // ---------- small helpers ----------
  const el = (tag, cls, ...kids) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    e.append(...kids.filter((k) => k != null));
    return e;
  };
  const button = (cls, label, ...kids) => {
    const b = el('button', cls, ...kids);
    b.type = 'button';
    if (label) b.setAttribute('aria-label', label);
    return b;
  };
  const icon = (name) => {
    const s = document.createElementNS(SVG, 'svg');
    s.setAttribute('class', 'mk-i');
    s.setAttribute('aria-hidden', 'true');
    const u = document.createElementNS(SVG, 'use');
    u.setAttribute('href', `${SPRITE}#${name}`);
    s.append(u);
    return s;
  };
  const base = (p) => p.slice(p.lastIndexOf('/') + 1);
  const dirOf = (p) => (p.includes('/') ? p.slice(0, p.lastIndexOf('/')) : '');
  const KINDS = {
    rs: ['Rust', 'file-rs'], toml: ['TOML', 'file-toml'],
    json: ['JSON', 'file-json'], md: ['Markdown', 'file-md'],
  };
  const kind = (p) => KINDS[p.slice(p.lastIndexOf('.') + 1)] || ['Text', 'file-md'];
  const plural = (n, word) => `${n} ${word}${n === 1 ? '' : (word.endsWith('ch') ? 'es' : 's')}`;

  // ---------- state ----------
  const files = new Map(data.files.map((f) => [f.path, f]));
  const FIRST = 'crates/weep-lsp/src/markup.rs';
  const S = {
    open: [FIRST],
    active: FIRST,
    carets: { [FIRST]: { line: 11, col: 999 } },
    expanded: new Set(['crates', 'crates/weep-lsp', 'crates/weep-lsp/src', 'docs']),
    panels: {
      left: { open: true, size: 250, tab: 'files' },
      right: { open: true, size: 300, tab: 'search' },
      bottom: { open: true, size: 236, tab: 'git' },
    },
    changed: [
      { path: 'crates/weep-lsp/src/markup.rs', status: 'M', staged: false },
      { path: 'crates/weep-lsp/src/position.rs', status: 'A', staged: false },
      { path: 'docs/roadmap.md', status: 'M', staged: false },
    ],
    unsynced: 0,
    find: { q: 'edit', cs: false, word: false, re: false, closed: new Set() },
  };
  const statusOf = (path) => S.changed.find((c) => c.path === path)?.status;

  // ---------- highlighting: a line to [class, text] pairs, on the theme's textAttributes ----------
  const KEYWORDS = new Set(('as async await break const continue crate dyn else enum extern false fn for if impl in let loop '
    + 'match mod move mut pub ref return self Self static struct super trait true type unsafe use where while '
    + 'bool char str u8 u16 u32 u64 usize i8 i16 i32 i64 isize f32 f64').split(' '));
  const rust = (line) => {
    const out = [];
    const re = /(\/\/.*$)|("(?:\\.|[^"\\])*")|('(?:\\.|[^'\\])')|(#!?\[.*?\])|(\b\d[\d_]*(?:\.\d+)?\w*)|([A-Za-z_]\w*)|(\s+|.)/g;
    for (let m; (m = re.exec(line));) {
      const [text, com, str, chr, attr, num, id] = m;
      if (com) out.push(['com', text]);
      else if (str || chr) out.push(['str', text]);
      else if (attr) text.split(/([A-Z]\w*)/).forEach((part, i) => part && out.push([i % 2 ? 'type' : 'meta', part]));
      else if (num) out.push(['num', text]);
      else if (id) {
        const before = line.slice(0, m.index), after = line.slice(re.lastIndex);
        let cls = '';
        if (KEYWORDS.has(text)) cls = 'kw';
        else if (/\bfn $/.test(before)) cls = 'decl';
        else if (/^[A-Z][A-Z0-9_]+$/.test(text)) cls = 'field';
        else if (/^[A-Z]/.test(text)) cls = 'type';
        else if (/^(\(|!(?!=))/.test(after)) cls = 'call';
        else if (before.endsWith('.')) cls = 'field';
        else if (/^\s*(pub(\([a-z]+\))? )?$/.test(before) && /^:(?!:)/.test(after)) cls = 'field';
        out.push([cls, text]);
      } else out.push(['', text]);
    }
    return out;
  };
  const values = (text, json) => {
    const out = [];
    const re = /(#.*$)|("(?:\\.|[^"\\])*")|(\b(?:true|false|null)\b)|(-?\b\d[\d_.]*\b)|(\s+|.)/g;
    for (let m; (m = re.exec(text));) {
      const [t, com, str, word, num] = m;
      if (com && !json) out.push(['com', t]);
      else if (str) out.push([json && /^\s*:/.test(text.slice(re.lastIndex)) ? 'field' : 'str', t]);
      else if (word) out.push(['kw', t]);
      else if (num) out.push(['num', t]);
      else out.push(['', t]);
    }
    return out;
  };
  const toml = (line) => {
    if (/^\s*\[.*\]\s*$/.test(line)) return [['kw', line]];
    const key = /^(\s*)([\w.-]+)(?=\s*=)/.exec(line);
    return key ? [['', key[1]], ['field', key[2]], ...values(line.slice(key[0].length))] : values(line);
  };
  const markdown = (line) => {
    if (/^#{1,6}\s/.test(line)) return [['head-md', line]];
    return line.split(/(\*\*[^*]+\*\*|`[^`]+`)/).map((part, i) => [i % 2 ? (part[0] === '`' ? 'str' : 'bold') : '', part]);
  };
  const LEXERS = { rs: rust, toml, json: (line) => values(line, true), md: markdown };
  const paint = (path, line) => {
    const lex = LEXERS[path.slice(path.lastIndexOf('.') + 1)];
    return (lex ? lex(line) : [['', line]]).filter(([, t]) => t)
      .map(([cls, t]) => (cls ? el('span', `mk-${cls}`, t) : t));
  };

  // ---------- the skeleton ----------
  const island = (cls, key) => {
    const e = el('div', `mk-island ${cls}`);
    e.dataset.island = key;
    return e;
  };
  const toggles = {};
  const toolbar = el('div', 'mk-toolbar');
  {
    const lights = el('span', 'mk-lights', el('i'), el('i'), el('i'));
    lights.setAttribute('aria-hidden', 'true');
    toolbar.append(lights);
    for (const [key, label] of [['left', 'Left panel'], ['bottom', 'Bottom panel'], ['right', 'Right panel']]) {
      const b = toggles[key] = button('mk-tb', label, icon(`panel-${key}`));
      b.addEventListener('click', () => togglePanel(key));
      toolbar.append(b);
    }
    const title = el('span', 'mk-title', 'weep', icon('branch'), 'main');
    const run = button('mk-tb', 'Run: show the terminal', icon('run'));
    run.addEventListener('click', () => showTool('bottom', 'terminal'));
    const find = button('mk-tb', 'Search in files', icon('search'));
    find.addEventListener('click', () => { showTool('right', 'search'); findInput.focus(); findInput.select(); });
    const still = (name, cls = '') => {
      const s = el('span', `mk-tb wide ${cls}`, icon(name));
      s.setAttribute('aria-hidden', 'true');
      return s;
    };
    toolbar.append(el('span', 'mk-sep wide'), still('grid'), still('user-add'), title,
      el('span', 'mk-space'), still('bolt', 'bolt'), run, find, still('bell'), still('settings'));
  }

  // A panel: its tab row and one pane per tool.
  const tools = {};   // panel key -> { tab name -> { tab, pane } }
  const panel = (key, cls, list) => {
    const isl = island(cls, key);
    const head = el('div', 'mk-head');
    tools[key] = {};
    for (const [name, label, pane] of list) {
      const tab = button('mk-tab', '', label);
      tab.addEventListener('click', () => showTool(key, name));
      tools[key][name] = { tab, pane };
      head.append(tab);
    }
    const plus = el('span', 'mk-plus', icon('add'));
    plus.setAttribute('aria-hidden', 'true');
    head.append(plus);
    isl.append(head, ...list.map(([, , pane]) => pane));
    return isl;
  };
  const pane = (...kids) => el('div', 'mk-pane', ...kids);

  const tree = el('div', 'mk-tree mk-scroll');
  const symbols = el('div', 'mk-tree mk-scroll');
  const left = panel('left', 'mk-side', [['files', 'Files', pane(tree)], ['symbols', 'Symbols', pane(symbols)]]);

  const tabs = el('div', 'mk-tabs');
  const code = el('div', 'mk-code mk-scroll');
  code.tabIndex = 0;
  code.setAttribute('role', 'group');
  code.setAttribute('aria-label', 'The editor. Arrow keys move the caret; nothing here can be edited.');
  const lines = el('div', 'mk-lines');
  const caret = el('span', 'mk-caret');
  const empty = el('div', 'mk-empty', 'No file is open. Pick one in Files.');
  code.append(lines);
  const editor = island('mk-editor focus', 'editor');
  editor.append(tabs, code, empty);

  const git = el('div', 'mk-git mk-scroll');
  const term = el('div', 'mk-term mk-scroll');
  const bottom = panel('bottom', 'mk-bottom', [['git', 'Git', pane(git)], ['terminal', 'Terminal', pane(term)]]);

  const findInput = el('input');
  findInput.type = 'text';
  findInput.value = S.find.q;
  findInput.spellcheck = false;
  findInput.setAttribute('aria-label', 'Search in the files shown');
  findInput.placeholder = 'Search';
  const findCount = el('div', 'cnt');
  findCount.setAttribute('aria-live', 'polite');
  const hits = el('div', 'mk-hits mk-scroll');
  const findBox = el('div', 'mk-field-box', findInput);
  for (const [flag, name, label] of [['cs', 'match-case', 'Match case'], ['word', 'whole-word', 'Whole words'], ['re', 'regex', 'Regular expression']]) {
    const b = button('mk-toggle', label, icon(name));
    b.setAttribute('aria-pressed', 'false');
    b.addEventListener('click', () => {
      S.find[flag] = !S.find[flag];
      b.setAttribute('aria-pressed', String(S.find[flag]));
      renderFind();
    });
    findBox.append(b);
  }
  findInput.addEventListener('input', () => { S.find.q = findInput.value; renderFind(); });
  const right = panel('right', 'mk-side', [['search', 'Search', pane(el('div', 'mk-find', findBox, findCount), hits)]]);

  const gaps = { left: el('div', 'mk-gap v'), right: el('div', 'mk-gap v'), bottom: el('div', 'mk-gap h') };
  const islands = { left, right, bottom, editor };
  const body = el('div', 'mk-body', left, gaps.left, el('div', 'mk-col', editor, gaps.bottom, bottom), gaps.right, right);

  const statusPath = el('span', 'path');
  const statusAt = el('span');
  const statusLang = el('span');
  const status = el('div', 'mk-status', statusPath, el('span', 'wide', 'LF'), statusAt, el('span', 'wide', 'UTF-8'), statusLang);

  // ---------- panels: shown, hidden, sized ----------
  const narrow = () => root.clientWidth < 700;
  function layout() {
    const P = S.panels;
    const w = body.clientWidth - 16, h = body.clientHeight;
    const room = w - 160 - (P.left.open ? 8 : 0) - (P.right.open ? 8 : 0);
    let l = P.left.open ? P.left.size : 0, r = P.right.open ? P.right.size : 0;
    if (l + r > room) r = P.right.open ? Math.max(140, room - l) : 0;
    if (l + r > room) l = P.left.open ? Math.max(140, room - r) : 0;
    left.style.width = `${l}px`;
    right.style.width = `${r}px`;
    bottom.style.height = `${Math.max(100, Math.min(P.bottom.size, h - 8 - 120))}px`;
    for (const key of ['left', 'right', 'bottom']) {
      islands[key].hidden = gaps[key].hidden = !P[key].open;
      toggles[key].setAttribute('aria-pressed', String(P[key].open));
      for (const [name, t] of Object.entries(tools[key])) {
        t.tab.classList.toggle('on', name === P[key].tab);
        t.pane.hidden = name !== P[key].tab;
      }
    }
  }
  function togglePanel(key) {
    const P = S.panels;
    P[key].open = !P[key].open;
    // A narrow window has room for one side panel.
    if (P[key].open && narrow() && key !== 'bottom') P[key === 'left' ? 'right' : 'left'].open = false;
    layout();
  }
  function showTool(key, name) {
    const P = S.panels;
    P[key].tab = name;
    if (!P[key].open) togglePanel(key); else layout();
    focusIsland(islands[key]);
    if (name === 'symbols') renderSymbols();
  }
  function focusIsland(isl) {
    for (const i of Object.values(islands)) i.classList.toggle('focus', i === isl);
  }
  root.addEventListener('pointerdown', (e) => { const i = e.target.closest('.mk-island'); if (i) focusIsland(i); }, true);
  root.addEventListener('focusin', (e) => { const i = e.target.closest('.mk-island'); if (i) focusIsland(i); });

  // A gap is dragged to resize the panel beside it; the line in it follows the pointer.
  for (const [key, axis, sign] of [['left', 'x', 1], ['right', 'x', -1], ['bottom', 'y', -1]]) {
    const gap = gaps[key];
    const at = (e) => (axis === 'x' ? e.clientX : e.clientY);
    gap.addEventListener('pointermove', (e) => {
      const r = gap.getBoundingClientRect();
      gap.style.setProperty('--mk-at', axis === 'x' ? `${e.clientY - r.top}px` : `${e.clientX - r.left}px`);
    });
    gap.addEventListener('pointerdown', (e) => {
      e.preventDefault();
      gap.setPointerCapture(e.pointerId);
      gap.classList.add('drag');
      const from = at(e);
      const size = axis === 'x' ? islands[key].offsetWidth : islands[key].offsetHeight;
      const move = (ev) => { S.panels[key].size = Math.max(axis === 'x' ? 140 : 100, size + sign * (at(ev) - from)); layout(); };
      const up = () => {
        gap.classList.remove('drag');
        gap.removeEventListener('pointermove', move);
        // Keep what the layout allowed, so the next drag starts from what is seen.
        S.panels[key].size = axis === 'x' ? islands[key].offsetWidth : islands[key].offsetHeight;
      };
      gap.addEventListener('pointermove', move);
      gap.addEventListener('pointerup', up, { once: true });
      gap.addEventListener('pointercancel', up, { once: true });
    });
  }

  // ---------- Files ----------
  const treeRoot = { kids: new Map() };
  for (const path of files.keys()) {
    let node = treeRoot, at = '';
    for (const part of path.split('/')) {
      at = at ? `${at}/${part}` : part;
      if (!node.kids.has(part)) node.kids.set(part, { name: part, path: at, kids: new Map(), file: at === path });
      node = node.kids.get(part);
    }
  }
  function renderTree() {
    const rows = [el('div', 'mk-row', 'weep')];
    rows[0].style.paddingLeft = '14px';
    const walk = (node, depth) => {
      const kids = [...node.kids.values()].sort((a, b) => (a.file - b.file) || a.name.localeCompare(b.name));
      for (const kid of kids) {
        const row = button('mk-row');
        row.style.paddingLeft = `${5 + depth * 16}px`;
        if (kid.file) {
          const st = statusOf(kid.path);
          if (st) row.classList.add(st);
          row.classList.toggle('on', kid.path === S.active);
          row.append(icon(kind(kid.path)[1]), el('span', 'name', kid.name), ...(st ? [el('span', 'mk-dot')] : []));
          row.addEventListener('click', () => openFile(kid.path));
        } else {
          const open = S.expanded.has(kid.path);
          row.setAttribute('aria-expanded', String(open));
          row.append(icon(open ? 'chevron-down' : 'chevron-right'), el('span', 'name', kid.name));
          row.addEventListener('click', () => {
            if (!S.expanded.delete(kid.path)) S.expanded.add(kid.path);
            renderTree();
          });
        }
        rows.push(row);
        if (!kid.file && S.expanded.has(kid.path)) walk(kid, depth + 1);
      }
    };
    walk(treeRoot, 1);
    tree.replaceChildren(...rows);
  }

  // ---------- Symbols: the active file's outline, read off its lines ----------
  function outline(path) {
    const ext = path.slice(path.lastIndexOf('.') + 1);
    const out = [];
    files.get(path).lines.forEach((text, i) => {
      let m;
      if (ext === 'rs' && (m = /^(\s*)(?:pub(?:\([a-z]+\))?\s+)?(fn|struct|enum|trait|impl|mod|const|static|type)\s+([A-Za-z_]\w*)/.exec(text))) {
        out.push({ line: i + 1, depth: m[1].length / 4, kind: m[2], name: m[3] });
      } else if (ext === 'toml' && (m = /^\[(.+)\]\s*$/.exec(text))) out.push({ line: i + 1, depth: 0, kind: '[]', name: m[1] });
      else if (ext === 'md' && (m = /^(#{1,6})\s+(.*)$/.exec(text))) out.push({ line: i + 1, depth: m[1].length - 1, kind: m[1], name: m[2] });
      else if (ext === 'json' && (m = /^ {2,4}"([^"]+)"\s*:\s*[{[]/.exec(text))) out.push({ line: i + 1, depth: 0, kind: '{}', name: m[1] });
    });
    return out;
  }
  function renderSymbols() {
    if (S.panels.left.tab !== 'symbols') return;
    const list = S.active ? outline(S.active) : [];
    if (!list.length) { symbols.replaceChildren(el('div', 'mk-empty', S.active ? 'No symbols in this file.' : 'No file is open.')); return; }
    const at = S.carets[S.active]?.line || 1;
    const current = list.filter((s) => s.line <= at).pop();
    symbols.replaceChildren(...list.map((s) => {
      const row = button('mk-row', '', el('span', 'mk-kind', s.kind), el('span', 'name', s.name));
      row.style.paddingLeft = `${10 + s.depth * 16}px`;
      row.classList.toggle('on', s === current);
      row.addEventListener('click', () => openFile(S.active, s.line, 0, false));
      return row;
    }));
  }

  // ---------- the editor ----------
  let cell = 0;   // a character's width in the editor's face
  const cellWidth = () => {
    if (!cell) {
      const probe = el('span', '', '0'.repeat(40));
      probe.style.cssText = 'position:absolute;visibility:hidden;white-space:pre';
      code.append(probe);
      cell = probe.getBoundingClientRect().width / 40;
      probe.remove();
    }
    return cell || 7.8;
  };
  document.fonts?.ready.then(() => { cell = 0; placeCaret(false); });

  function renderTabs() {
    tabs.replaceChildren(...S.open.map((path) => {
      const open = button('open', '', icon(kind(path)[1]), base(path));
      open.addEventListener('click', () => openFile(path));
      const x = button('x', `Close ${base(path)}`, icon('close'));
      x.addEventListener('click', () => closeFile(path));
      const tab = el('div', 'mk-etab', open, x);
      tab.classList.toggle('on', path === S.active);
      return tab;
    }));
    tabs.querySelector('.on')?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }
  function renderEditor() {
    code.hidden = !S.active;
    empty.hidden = !!S.active;
    if (!S.active) { lines.replaceChildren(); return; }
    lines.replaceChildren(...files.get(S.active).lines.map((text, i) => {
      const ln = el('div', 'mk-ln', el('span', 'n', String(i + 1)), el('span', 't', ...paint(S.active, text)));
      ln.dataset.n = i + 1;
      return ln;
    }));
    code.scrollTop = code.scrollLeft = 0;
    placeCaret(true);
  }
  function placeCaret(reveal) {
    if (!S.active) { renderStatus(); return; }
    const text = files.get(S.active).lines;
    const c = S.carets[S.active] ||= { line: 1, col: 0 };
    c.line = Math.max(1, Math.min(text.length, c.line));
    c.col = Math.max(0, Math.min(text[c.line - 1].length, c.col));
    lines.querySelector('.cur')?.classList.remove('cur');
    const ln = lines.children[c.line - 1];
    if (!ln) return;
    ln.classList.add('cur');
    const x = 62 + c.col * cellWidth();
    caret.style.left = `${x - 1}px`;
    caret.remove();           // put in again, the blink starts over
    ln.append(caret);
    if (reveal) {
      const top = (c.line - 1) * 22;
      if (top < code.scrollTop + 22) code.scrollTop = top - 22;
      else if (top + 22 > code.scrollTop + code.clientHeight - 44) code.scrollTop = top + 66 - code.clientHeight;
      if (x > code.scrollLeft + code.clientWidth - 24) code.scrollLeft = x - code.clientWidth + 80;
      else if (x - 62 < code.scrollLeft) code.scrollLeft = Math.max(0, x - 62 - 40);
    }
    renderStatus();
    renderSymbols();
  }
  function renderStatus() {
    const c = S.active && S.carets[S.active];
    statusPath.textContent = S.active ? S.active.split('/').join(' / ') : '';
    statusAt.textContent = c ? `${c.line}:${c.col + 1}` : '';
    statusLang.textContent = S.active ? kind(S.active)[0] : '';
  }
  function openFile(path, line, col, focus = true) {
    if (!S.open.includes(path)) S.open.push(path);
    const fresh = S.active !== path;
    S.active = path;
    if (line) S.carets[path] = { line, col: col || 0 };
    if (focus) focusIsland(editor);
    renderTabs();
    if (fresh) renderEditor(); else placeCaret(true);
    renderTree();
  }
  function closeFile(path) {
    const i = S.open.indexOf(path);
    S.open.splice(i, 1);
    if (S.active === path) S.active = S.open[Math.min(i, S.open.length - 1)] || null;
    renderTabs(); renderEditor(); renderTree(); renderStatus(); renderSymbols();
  }
  code.addEventListener('pointerdown', (e) => {
    if (e.button || !S.active || e.target === code) return;   // the scrollbar is the scroller itself
    const ln = e.target.closest('.mk-ln');
    const c = S.carets[S.active];
    if (ln) {
      c.line = Number(ln.dataset.n);
      c.col = Math.round((e.clientX - ln.querySelector('.t').getBoundingClientRect().left) / cellWidth());
    } else { c.line = Infinity; c.col = Infinity; }
    placeCaret(false);
  });
  code.addEventListener('keydown', (e) => {
    if (!S.active || e.ctrlKey || e.metaKey || e.altKey) return;
    const text = files.get(S.active).lines;
    const c = S.carets[S.active];
    const page = Math.max(1, Math.floor(code.clientHeight / 22) - 1);
    switch (e.key) {
      case 'ArrowUp': c.line -= 1; break;
      case 'ArrowDown': c.line += 1; break;
      case 'PageUp': c.line -= page; break;
      case 'PageDown': c.line += page; break;
      case 'Home': c.col = 0; break;
      case 'End': c.col = Infinity; break;
      case 'ArrowLeft':
        if (c.col > 0) c.col -= 1; else if (c.line > 1) { c.line -= 1; c.col = Infinity; }
        break;
      case 'ArrowRight':
        if (c.col < text[c.line - 1].length) c.col += 1; else if (c.line < text.length) { c.line += 1; c.col = 0; }
        break;
      default: return;
    }
    e.preventDefault();
    placeCaret(true);
  });

  // ---------- Git ----------
  const message = el('input');
  message.type = 'text';
  message.placeholder = 'Commit message, press ⌘↩ to commit';
  message.setAttribute('aria-label', 'Commit message');
  const commit = button('mk-btn', '', 'Commit');
  const checkbox = (on, label, toggle) => {
    const b = button('mk-box', label, icon('check'));
    b.setAttribute('role', 'checkbox');
    b.setAttribute('aria-checked', String(on));
    b.addEventListener('click', toggle);
    return b;
  };
  const canCommit = () => message.value.trim() && S.changed.some((c) => c.staged);
  const doCommit = () => {
    if (!canCommit()) return;
    S.changed = S.changed.filter((c) => !c.staged);
    S.unsynced += 1;
    message.value = '';
    renderGit(); renderTree();
  };
  message.addEventListener('input', () => { commit.disabled = !canCommit(); });
  message.addEventListener('keydown', (e) => { if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) doCommit(); });
  commit.addEventListener('click', doCommit);
  const gitTop = [el('div', 'mk-field-box', message), el('div', 'acts', commit, icon('filter'))];
  function renderGit() {
    commit.disabled = !canCommit();
    const all = S.changed.length > 0 && S.changed.every((c) => c.staged);
    const rows = S.changed.map((c) => {
      const open = button('open', '', el('span', `mk-dot ${c.status}`), icon(kind(c.path)[1]),
        el('span', 'name', base(c.path)), el('span', 'dir', dirOf(c.path)));
      open.addEventListener('click', () => openFile(c.path));
      const box = checkbox(c.staged, `Stage ${base(c.path)}`, () => { c.staged = !c.staged; renderGit(); });
      return el('div', `mk-crow ${c.status}`, open, box);
    });
    const push = button('mk-btn', '', `Push ${plural(S.unsynced, 'commit')} to origin/main`);
    push.disabled = !S.unsynced;
    push.addEventListener('click', () => { S.unsynced = 0; renderGit(); });
    const head = document.createElement('h4');
    head.textContent = `Unsynced commits ↑${S.unsynced}`;
    git.replaceChildren(...gitTop,
      el('div', 'hdr', 'Changed files', el('span', 'cnt', String(S.changed.length)),
        checkbox(all, 'Stage all', () => { S.changed.forEach((c) => { c.staged = !all; }); renderGit(); })),
      ...rows,
      ...(S.changed.length ? [] : [el('div', 'mk-note', 'No changes.')]),
      head, push, el('div', '', el('span', 'mk-chip', 'main', icon('chevron-down'))));
  }

  // ---------- Terminal: one run, as cargo printed it ----------
  {
    const g = (t) => el('span', 'g', t), d = (t) => el('span', 'd', t), b = (t) => el('b', '', t);
    term.append(
      d('$ '), 'cargo test -p weep-lsp --lib markup::\n',
      b('    Finished'), ' `test` profile [unoptimized + debuginfo] target(s) in 30.38s\n',
      b('     Running'), ' unittests src/lib.rs (target/debug/deps/weep_lsp-bccd866f19a74634)\n\n',
      'running 2 tests\n',
      'test markup::tests::hover_shapes ... ', g('ok'), '\n',
      'test markup::tests::code_blocks_rules_and_markers ... ', g('ok'), '\n\n',
      'test result: ', g('ok'), '. 2 passed; 0 failed; 0 ignored; 0 measured; 104 filtered out; finished in 0.00s\n\n',
      d('$ '), el('span', 'cur'));
  }

  // ---------- Search: over the files shown ----------
  function query() {
    const f = S.find;
    if (!f.q) return null;
    let src = f.re ? f.q : f.q.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    if (f.word) src = `\\b(?:${src})\\b`;
    try { return new RegExp(src, f.cs ? 'g' : 'gi'); } catch { return undefined; }
  }
  function renderFind() {
    const re = query();
    if (!re) {
      findCount.textContent = re === null ? 'Type to search the files shown' : 'Not a regular expression';
      hits.replaceChildren();
      return;
    }
    let total = 0, groups = 0;
    const rows = [];
    for (const [path, file] of files) {
      const found = [];
      file.lines.forEach((text, i) => {
        const spans = [];
        re.lastIndex = 0;
        for (let m; (m = re.exec(text));) {
          if (!m[0]) { re.lastIndex += 1; continue; }
          spans.push([m.index, m.index + m[0].length]);
        }
        if (spans.length) found.push({ line: i + 1, text, spans });
      });
      if (!found.length) continue;
      const count = found.reduce((n, f) => n + f.spans.length, 0);
      total += count; groups += 1;
      const closed = S.find.closed.has(path);
      const head = button('mk-hit-file', '', icon(closed ? 'chevron-right' : 'chevron-down'), icon(kind(path)[1]),
        el('span', '', base(path)), el('span', 'dir', dirOf(path)), el('span', 'cnt', String(count)));
      head.setAttribute('aria-expanded', String(!closed));
      head.addEventListener('click', () => {
        if (!S.find.closed.delete(path)) S.find.closed.add(path);
        renderFind();
      });
      rows.push(head);
      if (closed) continue;
      for (const f of found) {
        const cut = f.text.length - f.text.trimStart().length;
        const parts = [];
        let at = cut;
        for (const [a, b] of f.spans) {
          parts.push(f.text.slice(at, a), el('mark', '', f.text.slice(a, b)));
          at = b;
        }
        parts.push(f.text.slice(at));
        const row = button('mk-hit', '', el('span', 'n', String(f.line)), el('span', '', ...parts));
        row.addEventListener('click', () => openFile(path, f.line, f.spans[0][0]));
        rows.push(row);
      }
    }
    findCount.textContent = total ? `${plural(total, 'match')} in ${plural(groups, 'file')}` : 'No matches';
    hits.replaceChildren(...rows);
  }

  // ---------- first paint ----------
  root.setAttribute('role', 'group');
  root.setAttribute('aria-label', "A mockup of WEEP's window that answers the pointer: panels, files, tabs, a caret and search.");
  root.replaceChildren(toolbar, body, status);
  {
    const w = root.clientWidth, P = S.panels;
    P.right.open = w >= 900;
    P.left.open = w >= 560;
    if (w < 1000) P.left.size = 220;
    if (root.clientHeight < 640) P.bottom.size = 190;
  }
  renderTree(); renderTabs(); renderGit(); renderFind(); layout(); renderEditor();
  new ResizeObserver(layout).observe(root);
})();
