// What doesn't fit on a page: cut off, in two lines where one belongs, or over its neighbour. For langs.mjs and langs-web.mjs.
export const TIGHT = `
  const out = [], seen = (e) => { const r = e.getBoundingClientRect(), s = getComputedStyle(e); return r.width > 2 && r.height > 2 && s.visibility !== 'hidden' && s.opacity !== '0' && r.right > 0 && r.left < innerWidth && r.bottom > 0 && r.top < innerHeight; };
  const say = (e, what) => out.push(what + ': <' + e.tagName.toLowerCase() + ' ' + (typeof e.className === 'string' ? e.className : '') + '> ' + e.textContent.trim().slice(0, 60));
  const top = [...document.querySelectorAll('dialog[open], .hz-dialog, .hz-menu, .hz-editor, .ph-sheet')].filter(seen).pop() ?? document.querySelector('.hz-app:not([inert])') ?? document.body;
  for (const e of top.querySelectorAll('button, label, h1, h2, h3, th, summary, .hz-pick, .hz-label, .hz-toast')) {
    if (!seen(e) || !e.textContent.trim() || e.closest('.hz-card, .hz-tree, .hz-tags, .hz-themes')) continue;
    const walk = document.createTreeWalker(e, NodeFilter.SHOW_TEXT), box = e.getBoundingClientRect(), several = e.querySelectorAll('small, em, p').length > 0 || e.querySelector('b + span, b + br');
    for (let t; (t = walk.nextNode()); ) {
      if (!t.data.trim() || t.parentElement.tagName === 'OPTION' || getComputedStyle(t.parentElement).display === 'none') continue; // (a closed list's texts have places too)
      const r = document.createRange(); r.selectNodeContents(t);
      const rows = [...new Set([...r.getClientRects()].filter((q) => q.width > 1).map((q) => Math.round(q.top / 4)))], b = r.getBoundingClientRect();
      if (/BUTTON|TH/.test(e.tagName) && rows.length > 1 && !several) say(e, 'two lines');
      if (b.right > box.right + 2 || b.left < box.left - 2) say(e, 'over its edge');
      const p = t.parentElement; if (p.scrollWidth > p.clientWidth + 2 && getComputedStyle(p).overflowX === 'hidden') say(e, 'cut off');
    }
  }
  if (document.documentElement.scrollWidth > innerWidth + 2) out.push('the page is wider than the window');
  const main = document.querySelector('.hz-main'); if (main && main.scrollWidth > main.clientWidth + 2) out.push('the main part is wider than its room: ' + [...main.querySelectorAll('*')].filter((e) => e.getBoundingClientRect().right > main.getBoundingClientRect().right + 2).slice(0, 2).map((e) => e.tagName + '.' + e.className + ' ' + e.textContent.slice(0, 40)).join(' | '));
  // (What scrolls under a bar that stays is no fault.)
  const stays = (e) => { for (; e; e = e.parentElement) if (/fixed|sticky/.test(getComputedStyle(e).position)) return e; return null; };
  const buttons = [...top.querySelectorAll('button, select, input')].filter((e) => seen(e) && !e.closest('.hz-card, .hz-side'));
  buttons.forEach((a, i) => buttons.slice(i + 1, i + 6).forEach((b) => { if (a.contains(b) || b.contains(a) || stays(a) !== stays(b) || a.closest('header') !== b.closest('header')) return; const x = a.getBoundingClientRect(), y = b.getBoundingClientRect(); if (Math.min(x.right, y.right) - Math.max(x.left, y.left) > 3 && Math.min(x.bottom, y.bottom) - Math.max(x.top, y.top) > 3) say(a, 'over “' + b.textContent.trim().slice(0, 30) + '”'); }));
  return [...new Set(out)];`;
/** Text without the mark of the longer language: never translated. Names of files, folders, tags and worlds are nobody's to translate. */
export const PLAIN = `const out = [], walk = document.createTreeWalker(document.querySelector('.hz-app, .ph, #root') ?? document.body, NodeFilter.SHOW_TEXT);
  for (let t; (t = walk.nextNode()); ) { const e = t.parentElement, s = t.data.trim(); if (!/[A-Za-z]{3}/.test(s) || s.includes('¦') || e.querySelector('code') && e.textContent.includes('¦') || /^(DCIM|Best of|forest|mountain|lantern|blue sky|cat|window|snow|umbrella|tea|red door|autumn|river|night|train|garden|sea|Library|Films|Gallery|Chapter \\d+)$/.test(s) || e.closest('.hz-card, .hz-tree, .hz-tags, .hz-tag, .hz-themes, .hz-path, .hz-top, .hz-pinned, style, script, code, .st-place, .path') || /^(Hizou|Stash|English|Deutsch|Español)\\b|:\\\\|^\\d|\\.(png|jpg|mp4)$/.test(s)) continue; out.push(s.slice(0, 80) + '  <' + e.tagName.toLowerCase() + ' ' + e.className + '>'); }
  for (const e of document.querySelectorAll('[title], [aria-label], [placeholder]')) for (const a of ['title', 'aria-label', 'placeholder']) { const s = e.getAttribute(a); if (s && /[A-Za-z]{3}/.test(s) && !s.includes('¦') && !e.closest('.hz-card, .hz-tree, .hz-tags, .hz-themes') && !/:\\\\|\\.(png|jpg|mp4)/.test(s)) out.push(a + ': ' + s.slice(0, 80)); }
  return [...new Set(out)];`;
