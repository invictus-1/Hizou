// The library in memory. Everything the UI shows is sorted and filtered from here, so it never
// waits on the database.
import { invoke } from '@tauri-apps/api/core';

export type Row = {
  id: number; item: number; video: boolean; main: boolean; folder: number; name: string; title: string | null;
  size: number; modified: number; created: number; added: number; missing: boolean; w: number; h: number; dur: number;
  plays: number; played: number; o: number; fav: boolean; resume: number; watched: number; media: number;
};
/** The order library.rs sends them in. */
export const rowOf = (r: any[]): Row => ({
  id: r[0], item: r[1], video: r[2] === 0, main: !!r[3], folder: r[4], name: r[5], title: r[6], size: r[7], modified: r[8], created: r[9],
  added: r[10], missing: !!r[11], w: r[12] ?? 0, h: r[13] ?? 0, dur: r[14] ?? 0, plays: r[15], played: r[16] ?? 0, o: r[17], fav: !!r[18],
  resume: r[19], watched: r[20], media: r[21],
});

export type Folder = {
  id: number; root: number; parent: number | null; name: string; path: string; kids: Folder[];
  /** Totals for everything inside, subfolders included. */
  videos: number; images: number; size: number; modified: number; created: number; added: number; played: number; plays: number; o: number; dur: number;
  cover: Row | null;
};
export type Root = { id: number; path: string; private: boolean; videos: boolean; images: boolean };
export type Named = { id: number; name: string };
export type Library = {
  locked: boolean; hasPin: boolean; stashDir: string | null; roots: Root[]; rows: Row[]; folders: Map<number, Folder>; top: Folder[];
  tags: Named[]; tagged: Map<number, Set<number>>; collections: Named[]; inCollection: Map<number, number[]>;
};

const names = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });
export const label = (r: Row) => r.title || r.name.replace(/\.[^.]+$/, '');

export async function loadLibrary(): Promise<Library> {
  const v = await invoke<any>('library');
  const folders = new Map<number, Folder>();
  for (const [id, root, parent, name, path] of v.folders) {
    folders.set(id, { id, root, parent, name, path, kids: [], videos: 0, images: 0, size: 0, modified: 0, created: 0, added: 0, played: 0, plays: 0, o: 0, dur: 0, cover: null });
  }
  const tagged = new Map<number, Set<number>>();
  for (const [item, tag] of v.itemTags) (tagged.get(item) ?? tagged.set(item, new Set()).get(item)!).add(tag);
  const inCollection = new Map<number, number[]>();
  for (const [c, item] of v.collectionItems) (inCollection.get(c) ?? inCollection.set(c, []).get(c)!).push(item);
  return withTotals({ ...v, rows: v.rows.map(rowOf), folders, top: [], tagged, inCollection });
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
      if (r.media & 1 && (!f.cover || names.compare(r.name, f.cover.name) < 0)) f.cover = r;
    }
  }
  for (const f of lib.folders.values()) {
    if (!f.videos && !f.images) continue; // empty folders would only be in the way
    const up = f.parent == null ? undefined : lib.folders.get(f.parent);
    (up ? up.kids : lib.top).push(f);
  }
  for (const list of [lib.top, ...[...lib.folders.values()].map((f) => f.kids)]) list.sort((a, b) => names.compare(a.name, b.name));
  return lib;
}

/** Puts changed rows (after a play, a favourite...) into the library. */
export function patch(lib: Library, raw: any[][]): Library {
  const fresh = new Map(raw.map((r) => [r[0] as number, rowOf(r)]));
  return { ...lib, rows: lib.rows.map((r) => fresh.get(r.id) ?? r) };
}

/* ---------- Sorting ---------- */
export const SORTS = {
  name: 'Name', modified: 'Date modified', created: 'Date created', added: 'Date added', played: 'Last played',
  plays: 'Most played', o: 'O-count', dur: 'Length', size: 'Size', random: 'Shuffle',
} as const;
export type SortKey = keyof typeof SORTS;
export type Sort = { by: SortKey; desc: boolean; seed: number };

// A fixed shuffle for each seed, so the order holds still while you browse.
const shuffle = (id: number, seed: number) => { let x = Math.imul(id ^ seed, 0x9e3779b1); x ^= x >>> 15; x = Math.imul(x, 0x85ebca6b); return (x ^ (x >>> 13)) >>> 0; };

function sorted<T extends { id: number }>(list: T[], s: Sort, name: (x: T) => string): T[] {
  const dir = s.desc ? -1 : 1;
  if (s.by === 'random') return [...list].sort((a, b) => shuffle(a.id, s.seed) - shuffle(b.id, s.seed));
  if (s.by === 'name') return [...list].sort((a, b) => dir * names.compare(name(a), name(b)) || a.id - b.id);
  const k = s.by as keyof T;
  return [...list].sort((a, b) => dir * ((a[k] as number) - (b[k] as number)) || names.compare(name(a), name(b)) || a.id - b.id);
}

/* ---------- Views and filters ---------- */
export type View =
  | { t: 'videos' | 'images' | 'continue' | 'recent' | 'favorites' | 'folders' | 'stats' | 'settings' }
  | { t: 'folder' | 'collection' | 'tag'; id: number };
export const viewKey = (v: View) => ('id' in v ? `${v.t}:${v.id}` : v.t);

export const NO_FILTER = { kind: 'all', played: 'all', length: 'all', quality: 'all', tag: 0, missing: false };
export type Filter = typeof NO_FILTER;

export type Entry = { folder: Folder; row?: undefined } | { row: Row; folder?: undefined };

export function entries(lib: Library, v: View, sort: Sort, f: Filter, search: string, deep: boolean): Entry[] {
  const words = search.toLowerCase().split(/\s+/).filter(Boolean);
  const browsing = v.t === 'folder' || v.t === 'folders';
  // Searching inside a folder looks through everything under it.
  const flat = !browsing || deep || words.length > 0;
  let rows: Row[];
  if (v.t === 'folder') {
    const inside = new Set<number>([v.id]);
    if (flat) for (const id of inside) lib.folders.get(id)?.kids.forEach((k) => inside.add(k.id));
    rows = lib.rows.filter((r) => inside.has(r.folder));
  } else if (v.t === 'folders') rows = flat ? lib.rows : [];
  else {
    const set = v.t === 'collection' ? new Set(lib.inCollection.get(v.id)) : null;
    rows = lib.rows.filter((r) => r.main && (
      v.t === 'videos' ? r.video : v.t === 'images' ? !r.video : v.t === 'continue' ? r.resume > 5 && (!r.dur || r.resume < r.dur * 0.95)
        : v.t === 'recent' ? r.played > 0 : v.t === 'favorites' ? r.fav : v.t === 'tag' ? !!lib.tagged.get(r.item)?.has(v.id) : !!set?.has(r.item)));
  }
  rows = rows.filter((r) => {
    if (r.missing !== f.missing) return false;
    if (f.kind !== 'all' && (f.kind === 'video') !== r.video) return false;
    if (f.played !== 'all' && (f.played === 'yes') !== r.plays > 0) return false;
    if (f.length !== 'all' && !(r.video && (f.length === 'short' ? r.dur < 300 : f.length === 'medium' ? r.dur >= 300 && r.dur < 1200 : r.dur >= 1200))) return false;
    if (f.quality !== 'all' && Math.min(r.w, r.h) < Number(f.quality)) return false;
    if (f.tag && !lib.tagged.get(r.item)?.has(f.tag)) return false;
    if (words.length) {
      const text = `${r.title ?? ''} ${r.name} ${lib.folders.get(r.folder)?.path ?? ''}`.toLowerCase();
      if (!words.every((w) => text.includes(w))) return false;
    }
    return true;
  });
  const files = sorted(rows, v.t === 'recent' ? { by: 'played', desc: true, seed: 0 } : sort, label).map((row) => ({ row }) as Entry);
  if (flat || f.missing) return files;
  const kids = v.t === 'folder' ? lib.folders.get(v.id)?.kids ?? [] : lib.top;
  return [...sorted(kids, sort, (k) => k.name).map((folder) => ({ folder }) as Entry), ...files];
}

/** Pages of a gallery read in name order, however the grid is sorted. */
export const inPageOrder = (lib: Library, rows: Row[]) =>
  [...rows].sort((a, b) => names.compare(lib.folders.get(a.folder)?.path ?? '', lib.folders.get(b.folder)?.path ?? '') || names.compare(a.name, b.name));

/* ---------- Addresses and formatting ---------- */
export const coverUrl = (lib: Library, r: Row) => (r.media & 1 ? `https://media.hizou.example/cover/${r.item}.jpg` : r.video ? null : fileUrl(lib, r));
export const mediaUrl = (path: string) => `https://media.hizou.example/${path}`;
export function fileUrl(lib: Library, r: Row) {
  const f = lib.folders.get(r.folder)!;
  const root = lib.roots.find((x) => x.id === f.root)!;
  const rest = `${f.path}\\${r.name}`.slice(root.path.replace(/\\$/, '').length);
  return `https://lib-${f.root}.hizou.example${rest.split('\\').map(encodeURIComponent).join('/')}`;
}

export const clock = (s: number) => {
  const t = Math.round(s), h = Math.floor(t / 3600), m = Math.floor(t / 60) % 60, pad = (n: number) => String(n).padStart(2, '0');
  return h ? `${h}:${pad(m)}:${pad(t % 60)}` : `${m}:${pad(t % 60)}`;
};
export const bytes = (n: number) => {
  const i = n < 1024 ? 0 : Math.min(4, Math.floor(Math.log2(n) / 10));
  return `${(n / 1024 ** i).toFixed(i > 1 && n / 1024 ** i < 100 ? 1 : 0)} ${['B', 'KB', 'MB', 'GB', 'TB'][i]}`;
};
const day = new Intl.DateTimeFormat(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
const minute = new Intl.DateTimeFormat(undefined, { year: 'numeric', month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
export const date = (ms: number) => (ms ? day.format(ms) : '');
export const dateTime = (ms: number) => minute.format(ms);
export const many = (n: number, one: string, more = one + 's') => `${n.toLocaleString()} ${n === 1 ? one : more}`;
export const quality = (r: Row) => { const s = Math.min(r.w, r.h); return s >= 2160 ? '4K' : s >= 1440 ? '1440p' : s >= 1080 ? '1080p' : s >= 720 ? '720p' : ''; };
