// What Hizou says, in the language of whoever reads it. The English text is the key, and what isn't translated stays
// English. src/lang has the rest, and tests/words.mjs finds every text and checks them all.
//
// In a key, {name} is a place to fill, and what follows || is a hint for translators that nobody sees.
import { invoke } from '@tauri-apps/api/core';
import en from './lang/en.json';

export type Lang = 'en' | 'de' | 'es' | 'ru' | 'zh' | 'ja' | 'ko';
/** As the settings list them, each by its own name. */
export const LANGS: Array<[Lang, string]> = [['en', 'English'], ['de', 'Deutsch'], ['es', 'Español'], ['ru', 'Русский'], ['zh', '中文'], ['ja', '日本語'], ['ko', '한국어']];
export type Table = Record<string, string | string[]>;
type Values = Record<string, unknown>;

/** What Hizou speaks now. It's settled before anything else of the page is loaded (main.tsx). */
export let lang: Lang = 'en';
let table: Table = {};
const forms = en as Record<string, string[]>;

export function speak(l: Lang, words: Table) {
  lang = l; table = words; found = null;
  if (typeof document !== 'undefined') document.documentElement.lang = l;
}
/** Asks Hizou which language it is (src-tauri/src/words.rs). Without an answer it's English. */
export const learn = () => invoke<{ lang: Lang; words: Table; chosen: Lang | null }>('words', { system: navigator.language }).then((w) => { chosen = w.chosen; speak(w.lang, w.words); }).catch(() => {});
/** What was chosen in the settings. null: the same as Windows, or Android. */
export let chosen: Lang | null = null;

/** Which form a number takes: Russian has three, Chinese, Japanese and Korean one. */
const form = (n: number) => (lang === 'zh' || lang === 'ja' || lang === 'ko' ? 0
  : lang === 'ru' ? (n % 10 === 1 && n % 100 !== 11 ? 0 : n % 10 >= 2 && n % 10 <= 4 && (n % 100 < 12 || n % 100 > 14) ? 1 : 2) : n === 1 ? 0 : 1);

/** Whether the number stands in the text or right above it. Without it only one or several matters: Russian says "21 file", but
    it doesn't call 21 files "it". */
const shows = (key: string) => key.includes('{n}') || key.endsWith('||under a big number');

/** A number as the language writes it. */
export const num = (n: number, more?: Intl.NumberFormatOptions) => n.toLocaleString(lang, more);
/** For dates, and for sorting. English as it's written where this PC is. */
export const locale = () => (lang === 'en' ? navigator.languages?.find((l) => /^en\b/i.test(l)) ?? 'en' : lang);
/** A shortcut as the keys are called on that language's keyboard: Strg+S. */
export const keys = (s: string) => s.replace(/Ctrl|Shift|Enter|Del\b/g, (k) => ({ Ctrl: tr('Ctrl||key'), Shift: tr('Shift||key'), Enter: tr('Enter||key'), Del: tr('Del||key') })[k]!);
/** Whole sentences, one after the other. */
export const sentences = (...all: unknown[]) => all.filter(Boolean).join(gap());
/** What stands between two sentences. */
export const gap = () => (lang === 'zh' || lang === 'ja' ? '' : ' ');

const fill = (text: string, values: Values) => text.replace(/\{(\w+)\}/g, (all, k) => (values[k] == null ? all : typeof values[k] === 'number' ? num(values[k] as number) : String(values[k])));
/** Without what comes after ||, which only tells two meanings of one word apart. */
const plain = (key: string) => key.split('||')[0];
const one = (key: string) => { const t = table[key]; return typeof t === 'string' ? t : plain(key); };

/** Marks a text that is translated later, where it's shown. */
export const key = (text: string) => text;
/** The same for one that is counted. */
export const counted = (text: string) => text;
/** A text in the chosen language. */
export const tr = (key: string, values: Values = {}) => fill(one(key), values);
/** The same for `n` things: the key is the English for many, and lang/en.json has the one for a single thing. */
export function trn(key: string, n: number, values: Values = {}) {
  const has = table[key], all = has ? [has].flat() : forms[key] ?? [plain(key)];
  return fill(all[Math.min(!has ? (n === 1 ? 0 : 1) : shows(key) ? form(n) : n === 1 ? 0 : all.length - 1, all.length - 1)], { n, ...values });
}
/** The text around its places, for when something else than text goes into one of them (rich.tsx). */
export const pieces = (key: string) => one(key).split(/\{(\w+)\}/);

/* ---------- what Hizou itself answers ---------- */

type Known = { key: string; at?: number; test: RegExp; names: string[]; size: number };
let found: Known[] | null = null;
const plainly = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
/** Finds the text with places that `text` was made from. */
function known(key: string, text: string, at?: number): Known {
  const parts = text.split(/\{(\w+)\}/), names = parts.filter((_, i) => i % 2);
  return { key, at, names, size: parts.filter((_, i) => !(i % 2)).join('').length, test: new RegExp('^' + parts.map((p, i) => (i % 2 ? '([^]*?)' : plainly(p))).join('') + '$') };
}
/** Rust answers in English, with names and numbers already in it (its messages are also looked at by Hizou itself). This
    finds which text that was, the one with the most words of its own, and says it in the chosen language. */
export function said(text: unknown): string {
  const s = String(text instanceof Error ? text.message : text);
  if (lang === 'en' || !s) return s;
  const t = table[s];
  if (typeof t === 'string') return t;
  found ??= Object.keys(table).filter((k) => k.includes('{') && !k.includes('||')).flatMap((k) => (Array.isArray(table[k]) ? (forms[k] ?? []).map((f, i) => known(k, f, i)) : [known(k, k)])).filter((k) => k.size > 5).sort((a, b) => b.size - a.size);
  for (const k of found) {
    const m = k.test.exec(s);
    if (!m) continue;
    // A sentence in a place is one of Hizou's own again, and so is what it's doing ({what}). A name stays what it is.
    const values = Object.fromEntries(k.names.map((n, i) => [n, / .*[.?!]$/s.test(m[i + 1]) ? (m[i + 1].startsWith(' ') ? gap() : '') + said(m[i + 1].trim()) : n === 'what' ? said(m[i + 1]) : m[i + 1]]));
    if (k.at === undefined) return tr(k.key, values);
    const n = k.at === 0 ? 1 : Number(String(values.n).replace(/\D/g, ''));
    return trn(k.key, n, { ...values, n });
  }
  // Several sentences, each known by itself.
  const parts = s.split(/(?<=[.?!:])(?:\s+)(?=[A-Z0-9])/);
  if (parts.length > 1) { const all = parts.map(said); if (all.some((p, i) => p !== parts[i])) return sentences(...all); }
  return s;
}
/** Hizou's own answer, for code that has to know what it was told: that is always the English one. */
export const answered = (e: unknown, text: string) => String(e).includes(text);
