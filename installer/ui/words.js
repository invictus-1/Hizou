// What the setup says, in Windows' language or the one chosen in Hizou. The English text is the key (src/lang), and what
// isn't translated stays English.
let table = {};

export function speak(lang, words) {
  table = words;
  document.documentElement.lang = lang;
}
/** Marks a text that is translated later. */
export const key = (text) => text;
export const tr = (text, values = {}) => (table[text] ?? text.split('||')[0]).replace(/\{(\w+)\}/g, (all, k) => values[k] ?? all);

/** The page's own texts, once: those with data-t, and what is read aloud. */
export function dress() {
  document.querySelectorAll('[data-t]').forEach((e) => { e.textContent = tr(e.textContent.trim()); });
  document.querySelectorAll('[aria-label]').forEach((e) => e.setAttribute('aria-label', tr(e.getAttribute('aria-label'))));
}
