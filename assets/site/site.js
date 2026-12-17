const $ = (s, e = document) => e.querySelector(s);
const api = (p, b) => fetch('/api/' + p, { method: 'POST', body: JSON.stringify(b || {}) }).then(r => r.json());
function el(tag, attrs, ...kids) {
  const e = document.createElement(tag);
  for (const k in attrs || {}) {
    if (k === 'class') e.className = attrs[k];
    else if (k.startsWith('on')) e[k] = attrs[k];
    else e.setAttribute(k, attrs[k]);
  }
  for (const c of kids.flat()) if (c != null) e.append(c.nodeType ? c : document.createTextNode(c));
  return e;
}
const app = $('#app');
let state;
const path = (location.pathname.replace(/\/+$/, '') || '/');
const host = u => { try { return new URL(u).host } catch { return u } };
const lockup = () => el('span', { class: 'lockup' }, el('img', { src: '/logo.png', alt: '' }), 'WAVE');

function applyTheme(t) {
  for (const k of ['bg', 'bar', 'tab', 'fg', 'mut', 'line', 'accent']) document.documentElement.style.setProperty('--' + k, t[k]);
}

function header() {
  const links = [['/newtab', 'Home'], ['/history', 'History'], ['/bookmarks', 'Bookmarks'], ['/downloads', 'Downloads'], ['/extensions', 'Extensions'], ['/themes', 'Themes']];
  return el('header', {}, el('a', { href: '/newtab' }, lockup()),
    el('nav', {}, links.map(([h, n]) => el('a', { href: h, class: path === h ? 'on' : '' }, n))));
}
const page = (title, sub, ...body) => { document.title = title + ' – Wave'; app.replaceChildren(header(), el('main', {}, el('h1', {}, title), el('p', { class: 'sub' }, sub), body)); };

async function newtab() {
  document.title = 'New Tab';
  const bms = await api('bookmarks');
  const go = q => {
    q = q.trim(); if (!q) return;
    location.href = /^[\w-]+(\.[\w-]+)+(\/.*)?$/.test(q) && !q.includes(' ') ? 'https://' + q
      : /^https?:\/\//.test(q) ? q : state.searchUrl + encodeURIComponent(q);
  };
  const input = el('input', { type: 'search', placeholder: 'Search the web or enter an address', autocomplete: 'off', autofocus: '' });
  const form = el('form', { onsubmit: e => { e.preventDefault(); go(input.value); } }, input);
  const tiles = el('div', { class: 'tiles' }, bms.slice(0, 8).map(b =>
    el('a', { class: 'tile', href: b.url }, el('i', {}, (host(b.url).replace(/^www\./, '')[0] || '?').toUpperCase()), el('span', {}, b.title))));
  app.replaceChildren(
    el('div', { class: 'hero' }, lockup(), form, bms.length ? tiles : null));
  input.focus();
}

async function history() {
  let items = await api('history');
  const list = el('div');
  const q = el('input', { type: 'search', placeholder: 'Search history', oninput: draw });
  const clear = el('button', { class: 'btn danger', onclick: async () => { if (confirm('Clear all browsing history?')) { await api('history/clear'); items = []; draw(); } } }, 'Clear history');
  function draw() {
    const f = q.value.toLowerCase();
    const shown = items.filter(h => !f || (h.title + h.url).toLowerCase().includes(f));
    list.replaceChildren();
    if (!shown.length) return list.append(el('p', { class: 'empty' }, items.length ? 'No matches.' : 'Nothing here yet — pages you visit will appear here.'));
    let day = '';
    for (const h of shown) {
      const d = new Date(h.ts * 1000), dl = d.toLocaleDateString(undefined, { weekday: 'long', month: 'long', day: 'numeric' });
      if (dl !== day) { day = dl; list.append(el('div', { class: 'day' }, dl)); }
      const row = el('div', { class: 'row' },
        el('time', {}, d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })),
        el('a', { class: 't', href: h.url }, el('b', {}, h.title || h.url), el('small', {}, host(h.url))),
        el('button', { class: 'x', title: 'Remove', onclick: async () => { await api('history/delete', { url: h.url, ts: h.ts }); items = items.filter(i => i !== h); draw(); } }, '×'));
      list.append(row);
    }
  }
  page('History', 'Pages you have visited.', el('div', { class: 'bar' }, q, el('a', { class: 'btn', href: '/import' }, 'Import…'), clear), list);
  draw();
}

async function bookmarks() {
  let items = await api('bookmarks');
  const list = el('div');
  function draw() {
    list.replaceChildren();
    if (!items.length) return list.append(el('p', { class: 'empty' }, 'No bookmarks yet — click the star in the address bar to save a page.'));
    for (const b of items) list.append(el('div', { class: 'row' },
      el('a', { class: 't', href: b.url }, el('b', {}, b.title), el('small', {}, b.url)),
      el('button', { class: 'x', title: 'Remove', onclick: async () => { await api('bookmarks/remove', { url: b.url }); items = items.filter(i => i !== b); draw(); } }, '×')));
  }
  page('Bookmarks', 'Your saved pages.', el('div', { class: 'bar' }, el('a', { class: 'btn', href: '/import' }, 'Import from another browser…')), list); draw();
}

const fmtSize = n => n < 1024 ? n + ' B' : n < 1048576 ? (n / 1024).toFixed(1) + ' KB' : n < 1073741824 ? (n / 1048576).toFixed(1) + ' MB' : (n / 1073741824).toFixed(2) + ' GB';

async function downloads() {
  let items = await api('downloads');
  const list = el('div'), err = el('div', { class: 'err' });
  const act = async (cmd, d) => { const r = await api('downloads/' + cmd, { id: d.id }); err.textContent = r.error || ''; };
  const clear = el('button', { class: 'btn danger', onclick: async () => { await api('downloads/clear'); items = await api('downloads'); draw(); } }, 'Clear finished');
  function draw() {
    list.replaceChildren();
    if (!items.length) return list.append(el('p', { class: 'empty' }, 'No downloads yet — files you download will appear here.'));
    for (const d of items) {
      const st = d.state === 'downloading' ? 'Downloading…' : d.state === 'failed' ? 'Failed or cancelled'
        : fmtSize(d.size) + ' · ' + new Date(d.ts * 1000).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' });
      list.append(el('div', { class: 'row' },
        el('div', { class: 't' }, el('b', {}, d.name), el('small', {}, st + ' · ' + host(d.url))),
        d.state === 'done' ? el('button', { class: 'btn', onclick: () => act('open', d) }, 'Open') : null,
        d.state === 'done' ? el('button', { class: 'btn', onclick: () => act('show', d) }, 'Show in folder') : null,
        el('button', { class: 'x', title: 'Remove from list', onclick: async () => { await api('downloads/remove', { id: d.id }); items = items.filter(i => i !== d); draw(); } }, '×')));
    }
  }
  page('Downloads', 'Files you have downloaded. They are saved to your Downloads folder.', el('div', { class: 'bar' }, clear), err, list);
  draw();
  setInterval(async () => { if (items.some(d => d.state === 'downloading')) { items = await api('downloads'); draw(); } }, 1500);
}

async function importer() {
  const srcs = await api('import/detect');
  const list = el('div');
  if (!srcs.length) list.append(el('p', { class: 'empty' }, 'No other browsers with importable data were found on this PC.'));
  for (const s of srcs) {
    const b = el('input', { type: 'checkbox', ...(s.bookmarks ? { checked: '' } : { disabled: '' }) });
    const h = el('input', { type: 'checkbox', ...(s.history ? { checked: '' } : { disabled: '' }) });
    const msg = el('div', { class: 'imsg' });
    const go = el('button', { class: 'btn pri', onclick: async () => {
      go.disabled = true; msg.className = 'imsg'; msg.textContent = 'Importing…';
      const r = await api('import/run', { id: s.id, bookmarks: b.checked, history: h.checked });
      go.disabled = false;
      if (r.error) { msg.className = 'imsg err'; msg.textContent = r.error; return; }
      msg.textContent = 'Imported ' + r.bookmarks.toLocaleString() + ' new bookmark' + (r.bookmarks === 1 ? '' : 's') + ' and ' + r.history.toLocaleString() + ' history entr' + (r.history === 1 ? 'y' : 'ies') + '.';
    } }, 'Import');
    list.append(el('div', { class: 'ext' },
      el('div', { class: 't' }, el('b', {}, s.name), el('p', {}, 'Profile: ' + s.profile),
        el('div', { class: 'perms' }, el('label', { class: 'chk' }, b, el('span', {}, 'Bookmarks')), el('label', { class: 'chk' }, h, el('span', {}, 'History (most recent 5,000 pages)'))), msg), go));
  }
  page('Import', 'Bring bookmarks and history from other browsers on this PC. Nothing is changed in those browsers, and pages you already have are skipped.',
    list,
    el('p', { class: 'sub' }, 'Passwords, cookies and extensions are not imported. If an import fails, close that browser and try again.'));
}

function themes() {
  const grid = el('div', { class: 'themes' });
  function draw() {
    grid.replaceChildren(...state.themes.map(t => el('div', { class: 'theme' + (t.id === state.settings.theme ? ' on' : ''), onclick: async () => {
      state.settings.theme = t.id; state.theme = t; await api('settings', { theme: t.id }); applyTheme(t); draw();
    } },
      el('div', { class: 'pv', style: `background:${t.bg}` }, el('i', { style: `background:${t.bar}` }), el('i', { style: `background:${t.tab}` }), el('i', { style: `background:${t.accent}` })),
      el('p', { style: `background:${t.bar};color:${t.fg}` }, t.name, t.id === state.settings.theme ? '✓' : ''))));
  }
  const engines = [['duckduckgo', 'DuckDuckGo'], ['google', 'Google'], ['bing', 'Bing'], ['brave', 'Brave Search']];
  const sel = el('select', { onchange: async () => { await api('settings', { search: sel.value }); } },
    engines.map(([v, n]) => el('option', { value: v, ...(v === state.settings.search ? { selected: '' } : {}) }, n)));
  const sleepOpts = [[0, 'Never'], [2, 'After 2 minutes'], [5, 'After 5 minutes'], [10, 'After 10 minutes'], [30, 'After 30 minutes'], [60, 'After 1 hour']];
  const sleepSel = el('select', { onchange: async () => { await api('settings', { sleep: Number(sleepSel.value) }); } },
    sleepOpts.map(([v, n]) => el('option', { value: v, ...(v === state.settings.sleep_minutes ? { selected: '' } : {}) }, n)));
  page('Themes', 'Choose how Wave looks. The tab bar, toolbar and Wave pages all follow your theme.', grid,
    el('h2', {}, 'Default search engine'), el('div', { style: 'max-width:280px' }, sel),
    el('h2', {}, 'Sleep inactive tabs'), el('p', { class: 'sub' }, 'Unused background tabs are unloaded to free memory and reload when you click them. Tabs playing media or holding typed text are never put to sleep.'), el('div', { style: 'max-width:280px' }, sleepSel));
  draw();
}

const PERMS = [['storage', 'Storage', 'Keep data between visits'], ['tabs', 'Tabs', 'Open tabs, read the current page URL and title'], ['bookmarks', 'Bookmarks', 'Read and add bookmarks'], ['history', 'History', 'Search your browsing history']];

async function passwords() {
  let items = await api('passwords');
  const list = el('div'), err = el('div', { class: 'err' });
  const clearAll = el('button', { class: 'btn danger', onclick: async () => {
    if (!items.length) return;
    if (confirm('Delete all ' + items.length + ' saved passwords? This cannot be undone.')) { await api('passwords/clear'); items = []; draw(); }
  } }, 'Delete all');
  function draw() {
    list.replaceChildren();
    if (!items.length) { list.append(el('p', { class: 'empty' }, 'No saved passwords yet. When you log in to a site, Wave offers to save it here.')); return; }
    for (const p of items) {
      const mask = el('span', {}, '••••••••');
      const reveal = el('button', { class: 'btn', onclick: async () => {
        if (reveal.textContent === 'Hide') { mask.textContent = '••••••••'; reveal.textContent = 'Show'; return; }
        const r = await api('passwords/reveal', { id: p.id });
        if (r.error) { err.textContent = r.error; return; }
        err.textContent = ''; mask.textContent = r.password; reveal.textContent = 'Hide';
      } }, 'Show');
      list.append(el('div', { class: 'row' },
        el('div', { class: 't' }, el('b', {}, host(p.origin)), el('small', {}, p.username + '  ·  ', mask)),
        reveal,
        el('button', { class: 'x', title: 'Delete', onclick: async () => { if (confirm('Delete the saved password for ' + host(p.origin) + ' (' + p.username + ')?')) { await api('passwords/remove', { id: p.id }); items = items.filter(i => i !== p); draw(); } } }, '×')));
    }
  }
  page('Passwords', 'Logins Wave has saved for you, kept on this PC only and encrypted with your Windows account. A saved password stays here until you delete it — nothing here expires on its own.',
    el('div', { class: 'bar' }, clearAll), err, list);
  draw();
}

async function extensions() {
  let items = await api('extensions');
  const mine = el('div'), builtin = el('div');
  const exportJson = e => JSON.stringify({ wave_extension: 1, name: e.name, description: e.description, matches: e.matches, permissions: e.permissions || [], css: e.css, js: e.js }, null, 2);
  const card = e => el('div', { class: 'ext' },
    el('div', { class: 't' }, el('b', {}, e.name), el('p', {}, e.description || 'No description.'),
      el('code', {}, 'Runs on: ' + e.matches.join(', ')), el('br'),
      el('code', {}, 'Permissions: ' + ((e.permissions || []).length ? e.permissions.join(', ') : 'none'))),
    el('button', { class: 'btn', title: 'Copy this extension as JSON to share it', onclick: async ev => { await navigator.clipboard.writeText(exportJson(e)); ev.target.textContent = 'Copied!'; setTimeout(() => ev.target.textContent = 'Export', 1200); } }, 'Export'),
    e.builtin ? null : el('button', { class: 'x', title: 'Remove', onclick: async () => { if (confirm('Remove "' + e.name + '" and its stored data?')) { await api('extensions/remove', { id: e.id }); items = items.filter(i => i !== e); draw(); } } }, '×'),
    el('div', { class: 'sw' + (e.enabled ? ' on' : ''), title: e.enabled ? 'Enabled' : 'Disabled', onclick: async () => { await api('extensions/toggle', { id: e.id }); e.enabled = !e.enabled; draw(); } }));
  function draw() {
    builtin.replaceChildren(...items.filter(e => e.builtin).map(card));
    const c = items.filter(e => !e.builtin);
    mine.replaceChildren(...(c.length ? c.map(card) : [el('p', { class: 'empty' }, 'You have not made any extensions yet. Create or import one below.')]));
  }
  const f = n => $('[name=' + n + ']', form).value;
  const err = el('div', { class: 'err' });
  const permBoxes = PERMS.map(([id, n, d]) => el('label', { class: 'chk' }, el('input', { type: 'checkbox', name: 'perm-' + id }), el('span', {}, el('b', {}, n), ' — ' + d)));
  const form = el('div', { class: 'form' },
    el('label', {}, 'Name', el('input', { type: 'text', name: 'name', placeholder: 'My extension' })),
    el('label', {}, 'Description', el('input', { type: 'text', name: 'description', placeholder: 'What does it do?' })),
    el('label', {}, 'Run on pages matching (space or comma separated, * is a wildcard)', el('input', { type: 'text', name: 'matches', placeholder: '<all_urls>  or  https://*.example.com/*' })),
    el('label', {}, 'Permissions (what the wave API lets your code do)', el('div', { class: 'perms' }, permBoxes)),
    el('label', {}, 'CSS', el('textarea', { name: 'css', placeholder: 'body { background: #000 !important }' })),
    el('label', {}, 'JavaScript — receives a `wave` object for the permissions you tick', el('textarea', { name: 'js', placeholder: "wave.storage.get('n', 0).then(n => wave.storage.set('n', n + 1));" })),
    err,
    el('div', {}, el('button', { class: 'btn pri', onclick: async () => {
      const permissions = PERMS.map(p => p[0]).filter(id => $('[name=perm-' + id + ']', form).checked);
      const r = await api('extensions/add', { name: f('name'), description: f('description'), matches: f('matches'), css: f('css'), js: f('js'), permissions });
      if (r.error) { err.textContent = r.error; return; }
      err.textContent = ''; items = await api('extensions');
      for (const i of form.querySelectorAll('input[type=text],textarea')) i.value = '';
      for (const i of form.querySelectorAll('input[type=checkbox]')) i.checked = false;
      draw();
    } }, 'Add extension')));
  const imp = el('textarea', { placeholder: 'Paste an exported extension (JSON) here' });
  const ierr = el('div', { class: 'err' });
  const importer = el('div', { class: 'form' }, imp, ierr, el('div', {}, el('button', { class: 'btn', onclick: async () => {
    let j; try { j = JSON.parse(imp.value); } catch { ierr.textContent = 'That is not valid JSON.'; return; }
    if (!j || !j.name) { ierr.textContent = 'This does not look like a Wave extension.'; return; }
    const perms = (j.permissions || []).filter(p => PERMS.some(x => x[0] === p));
    const msg = 'Install "' + j.name + '"?\n\nIt will run on: ' + (j.matches || ['<all_urls>']).join(', ') + '\nPermissions: ' + (perms.length ? perms.join(', ') : 'none') + '\n\nOnly install extensions from people you trust: extension code runs inside the pages it matches.';
    if (!confirm(msg)) return;
    const r = await api('extensions/add', { name: j.name, description: j.description || '', matches: j.matches || ['<all_urls>'], css: j.css || '', js: j.js || '', permissions: perms });
    if (r.error) { ierr.textContent = r.error; return; }
    ierr.textContent = ''; imp.value = ''; items = await api('extensions'); draw();
  } }, 'Import extension')));
  page('Extensions', 'Small CSS and JavaScript add-ons that run on the pages you choose. Everything is stored on this computer.',
    el('p', {}, el('a', { class: 'btn pri', href: '/extensions/docs' }, 'API documentation')),
    el('h2', {}, 'Built into Wave'), builtin, el('h2', {}, 'Your extensions'), mine, el('h2', {}, 'Create an extension'), form, el('h2', {}, 'Import an extension'), importer);
  draw();
}

function docs() {
  const code = t => el('pre', {}, el('code', {}, t));
  const sec = (title, ...b) => [el('h2', {}, title), ...b];
  page('Extension API', 'Everything an extension can do. Extension JavaScript runs inside matching pages with a `wave` object in scope.',
    el('p', {}, el('a', { href: '/extensions' }, '← Back to extensions')),
    ...sec('Basics',
      el('p', {}, 'An extension has a name, one or more match patterns, optional CSS, optional JavaScript and a list of permissions. Patterns use * as a wildcard (https://*.example.com/*) or <all_urls>. CSS is injected as a style element; JavaScript runs once the page has loaded, wrapped so your variables never leak into the page.'),
      code("// In your extension's JavaScript:\nconsole.log('Running on', location.href);\nconsole.log(wave.permissions);   // e.g. ['storage']")),
    ...sec('Permissions',
      el('p', {}, 'The wave object only contains the APIs your extension asked for. Calling anything else is not possible, and the permissions are shown on the extension card and when someone imports it.'),
      el('ul', {}, PERMS.map(([id, n, d]) => el('li', {}, el('code', {}, id), ' — ' + d)))),
    ...sec('wave.storage  (permission: storage)',
      el('p', {}, 'Private to your extension, kept between visits and restarts, 256 KB limit. Values can be anything JSON can represent. All methods return promises.'),
      code("await wave.storage.get('count', 0)      // value, or the default\nawait wave.storage.set('count', 5)\nawait wave.storage.remove('count')\nawait wave.storage.clear()")),
    ...sec('wave.tabs  (permission: tabs)',
      code("wave.tabs.open('https://example.com')   // new tab, http(s) only\nconst t = await wave.tabs.current()         // { url, title } of this page")),
    ...sec('wave.bookmarks  (permission: bookmarks)',
      code("await wave.bookmarks.add()                              // bookmark this page\nawait wave.bookmarks.add({ url: 'https://example.com', title: 'Example' })\nconst all = await wave.bookmarks.list()                  // [{ url, title }]")),
    ...sec('wave.history  (permission: history)',
      code("const hits = await wave.history.search('rust', 10)  // [{ url, title, ts }], newest first")),
    ...sec('Example: bookmark with Alt+B',
      code("// permissions: bookmarks     matches: <all_urls>\nif (window.top === window) {\n  addEventListener('keydown', async e => {\n    if (e.altKey && e.key === 'b') {\n      const added = await wave.bookmarks.add();\n      document.title = (added ? '★ ' : '') + document.title;\n    }\n  });\n}")),
    ...sec('Sharing',
      el('p', {}, 'Use Export on any extension to copy it as JSON, and Import to install one from JSON. Importing shows the match patterns and permissions first.')),
    ...sec('Good to know',
      el('p', {}, 'Extension code shares the page\'s JavaScript world, so a page can see what your code puts in the DOM and can read anything your code writes into it. Keep secrets out of extensions. Errors are logged to the page console as [Wave extension: name].')));
}

(async () => {
  state = await api('state');
  applyTheme(state.theme);
  const routes = { '/extensions/docs': docs, '/import': importer, '/passwords': passwords, '/history': history, '/bookmarks': bookmarks, '/downloads': downloads, '/themes': themes, '/extensions': extensions };
  (routes[path] || newtab)();
})();
