// Numbers the headings, builds the table of contents from them, and switches theme and casing.
// The headings in index.html are the only source: h2 parts, h3 chapters, h4 sections.
(() => {
  const root = document.documentElement, KEY = 'tangents-manual-theme';
  let saved = null;
  try { saved = localStorage.getItem(KEY); } catch (e) { /* private mode */ }
  const system = window.matchMedia('(prefers-color-scheme: light)');
  // ?theme=light or ?theme=dark wins, then the visitor's choice, then the system's.
  const asked = new URLSearchParams(location.search).get('theme');
  const theme = () => asked || saved || (system.matches ? 'light' : 'dark');
  root.dataset.theme = theme();

  // The casing works the same way: ?case=lower, flow or regular, then the kept choice, then flow.
  const CASES = ['lower', 'flow', 'regular'], NAMES = ['all lower', 'flow', 'regular'], CASE_KEY = 'tangents-manual-case';
  const known = (c) => (CASES.includes(c) ? c : null);
  let casing = known(new URLSearchParams(location.search).get('case'));
  try { casing = casing || known(localStorage.getItem(CASE_KEY)); } catch (e) { /* private mode */ }
  casing = casing || 'flow';

  // The page is written in regular casing. Every text is read once, block by block, into its
  // three forms. Flow lowers the word that begins a block, a sentence in it, or a link to a
  // section, and "Part", "Figure" and "Table" before a number. It keeps a word in
  // class="name", one with a second capital and one with a digit. Labels, keys and code are
  // left alone in all three.
  const BLOCK = 'h1, h2, h3, h4, h5, p, li, td, th, dt, dd, caption, figcaption, .remark, .n, .t, .mark, main a[href^="#"], .edition a';
  const FIXED = 'code, kbd, .ui, svg, script, noscript, button, .case';
  const STARTS = /(?:^|[.!?:][”"’)]*\s)\s*[“"‘(]*$/;
  const flow = (word) => ((word.match(/\p{Lu}/gu) || []).length > 1 || /\d/.test(word) ? word : word[0].toLowerCase() + word.slice(1));
  const texts = () => {
    const before = new Map(), all = [], walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let node; (node = walk.nextNode());) {
      const at = node.parentElement, block = at.closest(BLOCK), regular = node.nodeValue;
      if (!block) continue;
      let past = before.get(block) || '';
      const add = (s) => { before.set(block, past + s); };
      // A link inside a sentence is a word of it.
      const outer = block.matches('a') ? block.parentElement.closest(BLOCK) : null;
      if (outer) before.set(outer, (before.get(outer) || '') + regular);
      if (at.closest(FIXED)) { add('x'); continue; }
      const named = at.closest('.name');
      const flowing = named ? regular : regular
        .replace(/[\p{L}\p{N}][\p{L}\p{N}♯♭-]*/gu, (word, i) => (STARTS.test(past + regular.slice(0, i)) ? flow(word) : word))
        .replace(/\b(Part|Parts|Figure|Table)(?=\s[IVX\d])/g, (word) => word.toLowerCase());
      add(regular);
      all.push({ node, regular, flow: flowing, lower: regular.toLowerCase() });
    }
    return all;
  };

  const ROMAN = ['I', 'II', 'III', 'IV', 'V', 'VI', 'VII', 'VIII', 'IX', 'X', 'XI', 'XII'];
  const make = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text) e.textContent = text; return e; };

  document.addEventListener('DOMContentLoaded', () => {
    const list = document.getElementById('toc-list'), links = new Map();
    const entry = (section, heading, number, into) => {
      const li = make('li', section.classList.contains('stub') ? 'stub' : ''), a = make('a');
      a.href = '#' + section.id;
      a.append(make('span', 'n', number), make('span', 't', heading.textContent));
      li.append(a);
      if (section.matches('.chapter.stub')) li.append(make('span', 'mark', 'not written yet'));
      into.append(li);
      heading.prepend(make('span', 'n', number + ' '));
      if (section.matches('.chapter.stub')) heading.append(make('span', 'mark', 'not written yet'));
      links.set(section.id, li);
      return li;
    };
    const parts = make('ol', 'parts');
    let chapter = 0;
    document.querySelectorAll('.part').forEach((part, p) => {
      const li = entry(part, part.querySelector('h2'), 'Part ' + ROMAN[p], parts), chapters = make('ol', 'chapters');
      li.append(chapters);
      part.querySelectorAll(':scope > .chapter').forEach((c) => {
        chapter++;
        const item = entry(c, c.querySelector('h3'), String(chapter), chapters);
        const inner = c.querySelectorAll(':scope > section');
        if (!inner.length) return;
        const sections = make('ol', 'sections');
        item.append(sections);
        inner.forEach((s, i) => entry(s, s.querySelector('h4'), chapter + '.' + (i + 1), sections));
      });
    });
    list.append(parts);
    document.querySelectorAll('figure').forEach((f, i) => f.querySelector('figcaption').prepend(make('b', '', 'Figure ' + (i + 1) + '. ')));
    // On a narrow screen a table's cells stand under each other, each with its column's name.
    const label = () => document.querySelectorAll('main table').forEach((t) => {
      const heads = [...t.querySelectorAll('thead th')].map((h) => h.textContent);
      t.querySelectorAll('tbody tr').forEach((r) => { let k = 0; for (const c of r.cells) { if (k) c.dataset.label = heads[k]; k += c.colSpan; } });
    });
    const all = texts(), slider = document.querySelector('.case input');
    const set = (c) => {
      casing = root.dataset.case = c;
      for (const t of all) t.node.nodeValue = t[c];
      label();
      slider.value = CASES.indexOf(c);
      slider.setAttribute('aria-valuetext', NAMES[CASES.indexOf(c)]);
      slider.parentElement.title = 'casing: ' + NAMES[CASES.indexOf(c)];
    };
    set(casing);
    slider.addEventListener('input', () => {
      set(CASES[slider.value]);
      try { localStorage.setItem(CASE_KEY, casing); } catch (e) { /* not kept */ }
    });
    // The headings' targets move when the numbers go in: go to the address again.
    if (location.hash) { const to = document.getElementById(location.hash.slice(1)); if (to) to.scrollIntoView(); }

    const button = document.querySelector('.theme'), nav = document.querySelector('.toc'), open = nav.querySelector('.open');
    const show = (t) => { root.dataset.theme = t; button.textContent = t === 'light' ? 'dark' : 'light'; button.setAttribute('aria-label', 'switch to the ' + button.textContent + ' theme'); };
    show(theme());
    button.addEventListener('click', () => {
      saved = root.dataset.theme === 'light' ? 'dark' : 'light';
      try { localStorage.setItem(KEY, saved); } catch (e) { /* not kept */ }
      show(saved);
    });
    system.addEventListener('change', () => { if (!saved && !asked) show(theme()); });
    const fold = (on) => { nav.classList.toggle('is-open', on); open.setAttribute('aria-expanded', String(on)); };
    open.addEventListener('click', () => fold(!nav.classList.contains('is-open')));
    list.addEventListener('click', (e) => { if (e.target.closest('a')) fold(false); });

    // The chapter or section in view is marked in the contents.
    const sections = [...links.keys()].map((id) => document.getElementById(id));
    let now = null, due = false;
    const mark = () => {
      due = false;
      let id = null;
      for (const s of sections) if (s.getBoundingClientRect().top < 140) id = s.id;
      if (id === now) return;
      if (now) links.get(now).classList.remove('here');
      now = id;
      if (!id) return;
      const li = links.get(id), a = li.querySelector('a');
      li.classList.add('here');
      if (getComputedStyle(nav).position === 'fixed') {
        const r = a.getBoundingClientRect(), box = list.getBoundingClientRect();
        if (r.top < box.top + 40 || r.bottom > box.bottom - 40) list.scrollTop += r.top - box.top - box.height / 3;
      }
    };
    addEventListener('scroll', () => { if (!due) { due = true; requestAnimationFrame(mark); } }, { passive: true });
    mark();
  });
})();
