// The library in memory. Everything the UI shows is sorted and filtered from here, so it never
// waits on the database.
import { invoke } from '@tauri-apps/api/core';
import { counted, key, locale, num, tr, trn } from './words';

export type Row = {
  id: number; item: number; video: boolean; main: boolean; folder: number; name: string; title: string | null;
  size: number; modified: number; created: number; added: number; missing: boolean; w: number; h: number; dur: number;
  plays: number; played: number; o: number; fav: boolean; resume: number; watched: number; media: number;
  /** Drawn or real, once tagged. */
  real: boolean | null;
  /** 1: there's an encrypted copy too. 2: that's all there is. */
  sealed: number;
  /** Place in the whole library sorted by name. */
  ord: number;
  /** What search looks through; filled in when first needed. */
  text?: string;
};
/** The order library.rs sends them in. */
export const rowOf = (r: any[]): Row => ({
  id: r[0], item: r[1], video: r[2] === 0, main: !!r[3], folder: r[4], name: r[5], title: r[6], size: r[7], modified: r[8], created: r[9],
  added: r[10], missing: !!r[11], w: r[12] ?? 0, h: r[13] ?? 0, dur: r[14] ?? 0, plays: r[15], played: r[16] ?? 0, o: r[17], fav: !!r[18],
  resume: r[19], watched: r[20], media: r[21], real: r[22] == null ? null : !!r[22], sealed: r[23] ?? 0, ord: r[24] ?? 0,
});

export type Folder = {
  id: number; root: number; parent: number | null; name: string; path: string; kids: Folder[];
  /** Totals for everything inside, subfolders included. */
  videos: number; images: number; size: number; modified: number; created: number; added: number; played: number; plays: number; o: number; dur: number;
  cover: Row | null;
  /** One of the vault's own folders (Store.tsx). 1: they can be changed. 2: they came from the PC, and the phone only reads them. */
  safe: 0 | 1 | 2;
  /** Only shows with the PIN. 2: because the folder it's in does. */
  hidden: 0 | 1 | 2;
};
export type Root = { id: number; path: string; private: boolean; videos: boolean; images: boolean };
export type Named = { id: number; name: string };
/** A saved search. It's worked out again each time, so new files join by themselves. */
export type Rule = { view: View; filter: Filter; search: string; deep: boolean; /** Subfolders that were left out (Subs.tsx). */ out?: number[] };
export type Smart = Named & { rule: Rule };
export type Library = {
  locked: boolean; hasPin: boolean; hasGate: boolean; sealed: boolean; ffmpeg: boolean; stashDir: string | null; roots: Root[]; rows: Row[]; folders: Map<number, Folder>; top: Folder[];
  collections: Named[]; smart: Smart[]; inCollection: Map<number, number[]>;
} & Tags;

/** `n` is how many items have it. `kind` 1 is a character. Blocked ones were removed by hand. */
export type Tag = { id: number; name: string; kind: number; fav: boolean; blocked: boolean; n: number };
/** The phone numbers its own items from here (db.rs). */
export const PHONE = 2 ** 40;
/** `at[slot]` to `at[slot + 1]` is where an item's tags are in `ids`: 200,000 items fit in a few MB. An
    item's slot is its number, or `low` and up for the phone's own. */
type Tags = { low: number; tags: Tag[]; tagById: Map<number, Tag>; at: Uint32Array; ids: Uint32Array; edits: Map<number, number[]> };
const NO_TAGS: Tags = { low: 1, tags: [], tagById: new Map(), at: new Uint32Array(2), ids: new Uint32Array(), edits: new Map() };

const withCounts = (t: Tags): Tags => {
  const n = new Map<number, number>();
  const add = (id: number) => n.set(id, (n.get(id) ?? 0) + 1);
  if (!t.edits.size) t.ids.forEach(add);
  else {
    for (let i = 0; i < t.at.length - 1; i++) if (!t.edits.has(i < t.low ? i : i - t.low + PHONE)) for (let k = t.at[i]; k < t.at[i + 1]; k++) add(t.ids[k]);
    for (const list of t.edits.values()) list.forEach(add);
  }
  const tags = t.tags.map((x) => ({ ...x, n: n.get(x.id) ?? 0 }));
  return { ...t, tags, tagById: new Map(tags.map((x) => [x.id, x])) };
};

export async function loadTags(): Promise<Tags> {
  const raw = await invoke<ArrayBuffer>('tags');
  const len = new DataView(raw).getUint32(0, true), n = new DataView(raw).getUint32(4 + len, true);
  const tags = (JSON.parse(new TextDecoder().decode(new Uint8Array(raw, 4, len))) as any[][]).map(([id, name, kind, fav, blocked]) => ({ id, name, kind, fav, blocked, n: 0 }));
  return withCounts({ ...NO_TAGS, tags, edits: new Map(), low: new DataView(raw).getUint32(8 + len, true), at: new Uint32Array(raw, 12 + len, n), ids: new Uint32Array(raw, 12 + len + n * 4) });
}

export const tagsOf = (t: Tags, item: number): ArrayLike<number> => {
  const i = item < PHONE ? (item < t.low ? item : -1) : t.low + item - PHONE;
  return t.edits.get(item) ?? (i >= 0 && i < t.at.length - 1 ? t.ids.subarray(t.at[i], t.at[i + 1]) : []);
};

/** Shows a tag being added or removed without loading all of them again. */
export function retag(lib: Library, items: number[], tag: number, on: boolean): Library {
  const edits = new Map(lib.edits);
  for (const i of items) { const rest = Array.from(tagsOf(lib, i)).filter((x) => x !== tag); edits.set(i, on ? [...rest, tag] : rest); }
  return { ...lib, ...withCounts({ ...lib, edits }) };
}

const names = new Intl.Collator(locale(), { numeric: true, sensitivity: 'base' });
export const label = (r: Row) => r.title || r.name.replace(/\.[^.]+$/, '');

/** `<Vault>` is on no disk. Where a path is shown, it reads like a folder's name. */
export const inVault = (path: string) => /^\/?<Vault>(?=[\\/]|$)/.test(path);
export const shownPath = (path: string) => path.replace(/^\/?<Vault>(?=[\\/]|$)/, tr('Vault'));
/** The folder that all the others are in. There's none before the first file goes in. */
export const vaultTop = (lib: Library) => [...lib.folders.values()].find((f) => f.safe === 1 && f.parent == null);

export async function loadLibrary(): Promise<Library> {
  const v = await invoke<any>('library');
  sealed = v.sealed || !!v.served; served = !!v.served;
  const folders = new Map<number, Folder>();
  const shut = new Map<number, string>(v.roots.filter((r: Root) => r.private).map((r: Root) => [r.id, r.path]));
  for (const [id, root, parent, name, path] of v.folders) {
    const safe = !inVault(path) ? 0 : served && !path.startsWith('/') ? 2 : 1, hidden = !shut.has(root) ? 0 : shut.get(root) === path ? 1 : 2;
    folders.set(id, { id, root, parent, name: safe && parent == null ? (safe === 2 ? tr('Vault on the PC') : tr('Vault')) : name, path: shownPath(path), safe, hidden, kids: [], videos: 0, images: 0, size: 0, modified: 0, created: 0, added: 0, played: 0, plays: 0, o: 0, dur: 0, cover: null });
  }
  const inCollection = new Map<number, number[]>();
  for (const [c, item] of v.collectionItems) (inCollection.get(c) ?? inCollection.set(c, []).get(c)!).push(item);
  const rows: Row[] = v.rows.map(rowOf);
  images = new Map(rows.filter((r) => !r.video && r.main).map((r) => [r.item, r]));
  const smart = v.smart.map((s: any) => ({ ...s, rule: JSON.parse(s.rule) }));
  return withTotals({ ...v, smart, rows, folders, top: [], inCollection, ...NO_TAGS });
}

/** Adds up what each folder holds and links folders to their subfolders. */
function withTotals(lib: Library): Library {
  for (const r of lib.rows) {
    if (r.missing) continue;
    for (let f = lib.folders.get(r.folder); f; f = f.parent == null ? undefined : lib.folders.get(f.parent)) {
      if (r.video) f.videos++; else f.images++;
      f.size += r.size; f.plays += r.plays; f.o += r.o; f.dur += r.dur;
      f.modified = Math.max(f.modified, r.modified); f.created = Math.max(f.created, r.created);
      f.added = Math.max(f.added, r.added); f.played = Math.max(f.played, r.played);
      if (r.media & 1 && (!f.cover || r.ord < f.cover.ord)) f.cover = r;
    }
  }
  for (const f of lib.folders.values()) {
    if (!f.videos && !f.images && f.safe !== 1) continue; // empty folders would only be in the way
    const up = f.parent == null ? undefined : lib.folders.get(f.parent);
    (up ? up.kids : lib.top).push(f);
  }
  for (const list of [lib.top, ...[...lib.folders.values()].map((f) => f.kids)]) list.sort((a, b) => names.compare(a.name, b.name));
  return lib;
}

/** Puts changed rows (after a play, a favourite...) into the library. */
export function patch(lib: Library, raw: any[][]): Library {
  const fresh = new Map(raw.map((r) => [r[0] as number, rowOf(r)]));
  return { ...lib, rows: lib.rows.map((r) => {
    const f = fresh.get(r.id);
    if (!f) return r;
    f.ord = r.ord;
    if (!f.video && f.main) images.set(f.item, f);
    return f;
  }) };
}

// The images on screen now, by item. Covers being made are noted right on the rows: nothing has to be
// sorted or drawn again, cards just use them from the next time they come into view.
let images = new Map<number, Row>();
/** True if one turned out to have another shape than was thought. */
export function newCovers(made: number[][]) {
  let other = false;
  for (const [item, media, w, h] of made) {
    const r = images.get(item);
    if (r) { r.media = media; if (w) { other ||= r.w !== w || r.h !== h; r.w = w; r.h = h; } }
  }
  return other;
}

/* ---------- Sorting ---------- */
export const SORTS = {
  name: tr('Name'), modified: tr('Date modified'), created: tr('Date created'), added: tr('Date added'), played: tr('Last played'),
  plays: tr('Most played'), o: tr('O-count'), dur: tr('Length'), size: tr('Size'), random: tr('Shuffle'),
} as const;
export type SortKey = keyof typeof SORTS;
export type Sort = { by: SortKey; desc: boolean; seed: number };

// A fixed shuffle for each seed, so the order holds still while you browse.
const shuffle = (id: number, seed: number) => { let x = Math.imul(id ^ seed, 0x9e3779b1); x ^= x >>> 15; x = Math.imul(x, 0x85ebca6b); return (x ^ (x >>> 13)) >>> 0; };

/** Puts each row straight in its place: several times faster than comparing 200,000 of them. */
function place(rows: Row[], key: (r: Row) => number): Row[] {
  const keys = Float64Array.from(rows, key), next = new Map<number, number>(), out = new Array<Row>(rows.length);
  keys.slice().sort().forEach((k, i) => { if (!next.has(k)) next.set(k, i); });
  rows.forEach((r, i) => { const at = next.get(keys[i])!; out[at] = r; next.set(keys[i], at + 1); });
  return out;
}
function sortedRows(rows: Row[], s: Sort): Row[] {
  if (s.by === 'random') return place(rows, (r) => shuffle(r.id, s.seed));
  const by = s.by, dir = s.desc ? -1 : 1;
  if (by === 'name') return place(rows, (r) => dir * r.ord);
  return place(place(rows, (r) => r.ord), (r) => dir * r[by] + 0); // + 0 turns -0 into 0
}

function sorted<T extends { id: number }>(list: T[], s: Sort, byName: (a: T, b: T) => number): T[] {
  const dir = s.desc ? -1 : 1;
  if (s.by === 'random') return [...list].sort((a, b) => shuffle(a.id, s.seed) - shuffle(b.id, s.seed));
  if (s.by === 'name') return [...list].sort((a, b) => dir * byName(a, b) || a.id - b.id);
  const k = s.by as keyof T;
  return [...list].sort((a, b) => dir * ((a[k] as number) - (b[k] as number)) || byName(a, b) || a.id - b.id);
}

/* ---------- Views and filters ---------- */
export type View =
  | { t: 'videos' | 'images' | 'continue' | 'recent' | 'favorites' | 'folders' | 'tags' | 'stats' | 'settings' | 'duplicates' | 'bin' }
  | { t: 'folder' | 'collection' | 'tag' | 'smart' | 'like'; id: number };
export const viewKey = (v: View) => ('id' in v ? `${v.t}:${v.id}` : v.t);

export const NO_FILTER = { kind: 'all', look: 'all', played: 'all', length: 'all', quality: 'all', tags: [] as number[], not: [] as number[], missing: false };
export type Filter = typeof NO_FILTER;

export type Entry = { folder: Folder; row?: undefined } | { row: Row; folder?: undefined };
/** The same file or folder, perhaps from an older list. */
export const same = (a: Entry, b: Entry) => (a.row ? a.row.id === b.row?.id : a.folder.id === b.folder?.id);

/** How much each item has in common with one, going by tags. Rare tags say more than common ones. */
function likeness(lib: Library, item: number): Map<number, number> {
  const mine = tagsOf(lib, item), all = lib.rows.length, worth = new Float64Array(Math.max(0, ...lib.tags.map((t) => t.id)) + 1), wanted = new Uint8Array(worth.length);
  for (const t of lib.tags) if (t.n) worth[t.id] = Math.log(1 + all / t.n) ** 2 * (t.kind === 1 ? 2 : 1);
  for (let i = 0; i < mine.length; i++) wanted[mine[i]] = 1;
  const out = new Map<number, number>();
  for (const r of lib.rows) {
    if (!r.main || r.missing || r.item === item) continue;
    const t = tagsOf(lib, r.item);
    let shared = 0, total = 0;
    for (let i = 0; i < t.length; i++) { const w = worth[t[i]] ?? 0; total += w; if (wanted[t[i]]) shared += w; }
    if (shared) out.set(r.item, shared / Math.sqrt(total));
  }
  return new Map([...out].sort((a, b) => b[1] - a[1]).slice(0, 300));
}

/** `deep`: a folder shows what's in its subfolders too, except in those in `out`. */
export function entries(lib: Library, v: View, sort: Sort, f: Filter, search: string, deep: boolean, out?: Set<number>): Entry[] {
  const words = search.toLowerCase().split(/\s+/).filter(Boolean);
  // A word also finds tags that have it as a whole word ("hair" finds blue hair, "car" doesn't find scarf).
  const meant = words.map((w) => new Set(lib.tags.filter((t) => t.n && t.name.toLowerCase().split(/[ ()]+/).includes(w)).map((t) => t.id)));
  const has = (r: Row, ids: Set<number>) => { const t = tagsOf(lib, r.item); for (let i = 0; i < t.length; i++) if (ids.has(t[i])) return true; return false; };
  const need = [...f.tags, ...(v.t === 'tag' ? [v.id] : [])].map((id) => new Set([id])), not = new Set(f.not);
  const browsing = v.t === 'folder' || v.t === 'folders';
  // Searching inside a folder looks through everything under it.
  const found = !browsing || words.length > 0 || f.tags.length + f.not.length > 0, flat = found || (deep && v.t === 'folder');
  let rows: Row[];
  const like = v.t === 'like' ? likeness(lib, v.id) : null;
  if (v.t === 'smart') {
    const rule = lib.smart.find((s) => s.id === v.id)?.rule;
    rows = rule && rule.view.t !== 'smart' ? entries(lib, rule.view, sort, { ...NO_FILTER, ...rule.filter }, rule.search, true, new Set(rule.out)).flatMap((e) => e.row ?? []) : [];
  } else if (like) rows = lib.rows.filter((r) => r.main && like.has(r.item));
  else if (v.t === 'folder') {
    const inside = new Set<number>([v.id]);
    if (flat) for (const id of inside) lib.folders.get(id)?.kids.forEach((k) => { if (!out?.has(k.id)) inside.add(k.id); });
    rows = lib.rows.filter((r) => inside.has(r.folder));
  } else if (v.t === 'folders') rows = flat ? lib.rows : [];
  else {
    const set = v.t === 'collection' ? new Set(lib.inCollection.get(v.id)) : null;
    rows = lib.rows.filter((r) => r.main && (
      v.t === 'videos' ? r.video : v.t === 'images' ? !r.video : v.t === 'continue' ? r.resume > 5 && (!r.dur || r.resume < r.dur * 0.95)
        : v.t === 'recent' ? r.played > 0 : v.t === 'favorites' ? r.fav : v.t === 'tag' || !!set?.has(r.item)));
  }
  rows = rows.filter((r) => {
    if (r.missing !== f.missing) return false;
    if (f.kind !== 'all' && (f.kind === 'video') !== r.video) return false;
    if (f.played !== 'all' && (f.played === 'yes') !== r.plays > 0) return false;
    if (f.length !== 'all' && !(r.video && (f.length === 'short' ? r.dur < 300 : f.length === 'medium' ? r.dur >= 300 && r.dur < 1200 : r.dur >= 1200))) return false;
    if (f.quality !== 'all' && Math.min(r.w, r.h) < Number(f.quality)) return false;
    if (f.look !== 'all' && r.real !== (f.look === 'real')) return false;
    if (need.length && !need.every((ids) => has(r, ids))) return false;
    if (not.size && has(r, not)) return false;
    if (words.length) {
      const text = (r.text ??= `${r.title ?? ''} ${r.name} ${lib.folders.get(r.folder)?.path ?? ''}`.toLowerCase());
      if (!words.every((w, i) => text.includes(w) || (meant[i].size > 0 && has(r, meant[i])))) return false;
    }
    return true;
  });
  if (like) return place(rows, (r) => -like.get(r.item)!).map((row) => ({ row }));
  const files = sortedRows(rows, v.t === 'recent' ? { by: 'played', desc: true, seed: 0 } : sort).map((row) => ({ row }) as Entry);
  if (found || f.missing) return files;
  const kids = v.t === 'folder' ? lib.folders.get(v.id)?.kids ?? [] : lib.top;
  return [...sorted(kids, sort, (a, b) => names.compare(a.name, b.name)).map((folder) => ({ folder }) as Entry), ...files];
}

/** Pages of a gallery read in name order, however the grid is sorted. */
export function inPageOrder(lib: Library, rows: Row[]) {
  const folders = [...new Set(rows.map((r) => r.folder))].sort((a, b) => names.compare(lib.folders.get(a)?.path ?? '', lib.folders.get(b)?.path ?? ''));
  const at = new Map(folders.map((id, i) => [id, i]));
  return place(place(rows, (r) => r.ord), (r) => at.get(r.folder)!);
}

/* ---------- Addresses and formatting ---------- */
/** The size and date are in the address so a cover that's made again isn't taken from the cache. */
export const coverUrl = (lib: Library, r: Row) => (served && !(r.media & 65) ? null /* it's still being made */ : r.media & 1 ? `${sealed ? VAULT + '/media' : 'https://media.hizou.example'}/cover/${r.item}.jpg?${r.w}x${r.h}-${r.modified}` : r.video ? null : fileUrl(lib, r));
export const mediaUrl = (path: string) => `${sealed ? VAULT + '/media' : 'https://media.hizou.example'}/${path}`;
/** With encryption on, every picture comes from secure.rs. */
const VAULT: string = import.meta.env.VITE_VAULT ?? 'http://vault.localhost'; // another one only for looking at the phone's pages in a browser
let sealed = false, /** On the phone, where they all do. */ served = false;
export function fileUrl(lib: Library, r: Row) {
  if (sealed) return `${VAULT}/file/${r.id}?${r.modified}`;
  const f = lib.folders.get(r.folder), root = f && lib.roots.find((x) => x.id === f.root);
  if (!root) return ''; // its folder has just gone
  const rest = `${f.path}\\${r.name}`.slice(root.path.replace(/\\$/, '').length);
  // The modified time makes an edited picture load again instead of coming from the cache.
  return `https://lib-${f.root}.hizou.example${rest.split('\\').map(encodeURIComponent).join('/')}?${r.modified}`;
}

export const clock = (s: number) => {
  const t = Math.round(s), h = Math.floor(t / 3600), m = Math.floor(t / 60) % 60, pad = (n: number) => String(n).padStart(2, '0');
  return h ? `${h}:${pad(m)}:${pad(t % 60)}` : `${m}:${pad(t % 60)}`;
};
export const bytes = (n: number) => {
  const i = n < 1024 ? 0 : Math.min(4, Math.floor(Math.log2(n) / 10)), more = i > 1 && n / 1024 ** i < 100 ? 1 : 0;
  return tr([key('{n} B'), key('{n} KB'), key('{n} MB'), key('{n} GB'), key('{n} TB')][i], { n: num(n / 1024 ** i, { minimumFractionDigits: more, maximumFractionDigits: more, useGrouping: false }) });
};
// Dates go with the words around them.
const day = new Intl.DateTimeFormat(locale(), { year: 'numeric', month: 'short', day: 'numeric' });
const minute = new Intl.DateTimeFormat(locale(), { year: 'numeric', month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
export const date = (ms: number) => (ms ? day.format(ms) : '');
export const dateTime = (ms: number) => minute.format(ms);
const THINGS = { file: counted('{n} files'), folder: counted('{n} folders'), video: counted('{n} videos'), image: counted('{n} images'), play: counted('{n} plays'), tag: counted('{n} tags'), match: counted('{n} matches') };
/** A number of things on its own. In a sentence, the whole sentence is translated. */
export const many = (n: number, what: keyof typeof THINGS) => trn(THINGS[what], n);
export const quality = (r: Row) => { const s = Math.min(r.w, r.h); return s >= 2160 ? '4K' : s >= 1440 ? '1440p' : s >= 1080 ? '1080p' : s >= 720 ? '720p' : ''; };
