import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { open as pickFolder } from '@tauri-apps/plugin-dialog';
import React, { useCallback, useDeferredValue, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { createPortal, flushSync } from 'react-dom';
import { Browse, type Acts } from './Browse';
import { entries, inPageOrder, same, type Entry, loadLibrary, newCovers, loadTags, label, many, NO_FILTER, patch, retag, tagsOf, SORTS, viewKey, type Filter, type Folder, type Library, type Row, type Sort, type Rule, type Smart, type SortKey, type View } from './model';
import { Compare, Delete, MoveTo } from './Files';
import { AskFolder, folderActs, Into, Out, stored, type Asked } from './Store';
import { Duplicates } from './Duplicates';
import { Subs } from './Subs';
import { Gate, Home, Lock } from './Home';
import { Bin, type Frame } from './Bin';
import type { Mode } from './layout';
import { hearts, slide, still } from './motion';
import { lookFor, startLook, SURPRISE, worldOf, WORLDS } from './worlds';
import { Details, Settings, Stats, Viewer, Welcome, type Taps, type Update } from './Panels';
import { Editor } from './edit/Editor';
import { Cutter } from './cut/Cutter';
import { forget, type Kept } from './kept';
import { Join } from './cut/Join';
import { saveCopies, VaultTrouble } from './Vault';
import { vaultNews, vaultPart, vaultText, type VaultDone, type VaultJob } from './vaultText';
import { Search, TagBox, TagsPage, taggerText, type TaggerNow } from './Tags';
import { moved, playerKey, reopen, TabStrip, type Tab } from './Tabs';
import { Button, cx, Dialog, Icon, IconButton, Menu, Pick, useSaved, type IconName, type MenuItem } from './ui';
import { lang, said, sentences, tr, trn } from './words';

/** As many as the player takes (player.rs). */
const MOST_TABS = 30;
type Job = { what: string; done: number; total: number } | null;
/** Images used to show their details first and videos to play. Now both show details, and a choice made for images stays. */
const firstTaps: Taps = { image: /"image":"open"/.test(localStorage.getItem('hizou.taps') ?? '') ? 'open' : 'details', video: 'details' };
/** The Bin's questions are windows here. */
const InDialog: Frame = ({ title, onClose, children }) => <Dialog title={title} onClose={onClose}>{children(onClose)}</Dialog>;
const NAV: Array<[View['t'], IconName, string]> = [['videos', 'film', tr('Videos')], ['images', 'image', tr('Images')], ['continue', 'resume', tr('Continue watching')], ['recent', 'history', tr('Recently played')], ['favorites', 'heart', tr('Favorites')], ['tags', 'tag', tr('Tags')]];

/** Keep the last folder readable. Earlier steps fold into one keyboard menu only when they no longer fit. */
function Trail({ trail, go }: { trail: Folder[]; go: (v: View) => void }) {
  const trigger = useRef<HTMLButtonElement>(null);
  const box = useRef<HTMLDivElement>(null), parents = useRef<HTMLSpanElement>(null), last = useRef<HTMLButtonElement>(null);
  const [short, shorten] = useState(false), [open, show] = useState<{ x: number; y: number } | null>(null);
  const current = trail[trail.length - 1];
  const steps: Exclude<MenuItem, '-'>[] = [
    { icon: 'folder', label: tr('Folders'), run: () => go({ t: 'folders' }) },
    ...trail.slice(0, -1).map(f => ({ icon: 'folder' as const, label: f.name, run: () => go({ t: 'folder', id: f.id }) })),
  ];
  useLayoutEffect(() => {
    const host = box.current, path = parents.current, end = last.current;
    if (!host || !path || !end) return;
    const fit = () => shorten(path.scrollWidth + end.scrollWidth + 4 > host.clientWidth);
    const observer = new ResizeObserver(fit);
    observer.observe(host);
    observer.observe(path);
    fit();
    return () => observer.disconnect();
  }, [current?.id, current?.name]);
  if (!current) return <button type="button" onClick={steps[0].run}>{tr('Folders')}</button>;
  return <div ref={box} className="hz-crumbs" title={trail.map(f => f.name).join(' / ')}>
    <span ref={parents} className={cx('hz-parents', short && 'folded')} aria-hidden={short}>
      {steps.map((s, i) => <React.Fragment key={i}><button type="button" tabIndex={short ? -1 : 0} onClick={s.run}>{s.label}</button><Icon name="next" size={12} /></React.Fragment>)}
    </span>
    {short && <><button type="button" ref={trigger} className="hz-ancestors" aria-label={tr('Parent folders')} aria-haspopup="menu" aria-expanded={!!open}
      onClick={e => { const r = e.currentTarget.getBoundingClientRect(); show({ x: r.left, y: r.bottom }); }}>…</button><Icon name="next" size={12} /></>}
    <button ref={last} type="button" onClick={() => go({ t: 'folder', id: current.id })}>{current.name}</button>
    {open && createPortal(<Menu {...open} items={steps} onDone={() => { show(null); trigger.current?.focus({ preventScroll: true }); }} />, document.body)}
  </div>;
}

function Tree({ f, depth, view, go, openIds, toggle, menu }: { f: Folder; depth: number; view: View; go: (v: View) => void; openIds: Set<number>; toggle: (id: number) => void; /** One of the vault's own folders. */ menu: (f: Folder, x: number, y: number) => void }) {
  const on = view.t === 'folder' && view.id === f.id, isOpen = openIds.has(f.id);
  return (
    <>
      <div className={cx('hz-nav hz-tree', on && 'on')} style={{ paddingLeft: 4 + depth * 14 }} onContextMenu={(e) => { if (f.safe === 1) { e.preventDefault(); menu(f, e.clientX, e.clientY); } }}>
        <button type="button" className={cx('hz-twist', isOpen && 'open')} style={{ visibility: f.kids.length ? 'visible' : 'hidden' }} aria-label={isOpen ? tr('Close {name}', { name: f.name }) : tr('Open {name}', { name: f.name })} onClick={() => toggle(f.id)}><Icon name="next" size={14} /></button>
        <button type="button" className="hz-nav-main" aria-current={on ? 'page' : undefined} title={f.path} onClick={() => go({ t: 'folder', id: f.id })}>{(f.hidden === 1 || (f.safe > 0 && f.parent == null)) && <Icon name="lock" size={14} />}<span>{f.name}</span><em>{(f.videos + f.images).toLocaleString(lang)}</em></button>
      </div>
      {isOpen && f.kids.map((k) => <Tree key={k.id} {...{ view, go, openIds, toggle, menu }} f={k} depth={depth + 1} />)}
    </>
  );
}

export default function App() {
  const [lib, setLib] = useState<Library | null>(null);
  const [empty, setEmpty] = useState(false);
  const [job, setJob] = useState<Job>(null);
  /** Encrypting, checking and the like (Vault.tsx). */
  const [vault, setVault] = useState<VaultJob>(null);
  const [trouble, setTrouble] = useState<VaultDone | null>(null);
  /** Into the vault's own folders, out of them, and what's asked about one (Store.tsx). */
  const [storing, setStoring] = useState<Row[]>([]), [outing, setOuting] = useState<Row[]>([]), [asked, setAsked] = useState<Asked | null>(null), [folderMenu, setFolderMenu] = useState<{ f: Folder; x: number; y: number } | null>(null);
  const [toast, setToast] = useState('');
  const [update, setUpdate] = useState<Update | null>(null);
  const [tagger, setTagger] = useState<TaggerNow>({ phase: '', done: 0, total: 0, error: null });
  const [picked, setPicked] = useState<Set<number>>(new Set());
  const [tagText, setTagText] = useState(['', '']);
  const [past, setPast] = useState<View[]>([]);
  // The doors open once per start, not when the page reloads for a new folder.
  const [atHome, setAtHome] = useSaved('home', true);
  const [first] = useState(() => atHome && !sessionStorage.getItem('hizou.in'));
  const [gate, setGate] = useState<'' | 'shut' | 'open'>(first ? 'shut' : '');
  const [slam, setSlam] = useState(false);
  /** The gates have a password and nobody has given it yet. There's nothing here but the gate then. */
  const [shut, setShut] = useState(false);
  const entered = useRef<() => void>();
  const [gateLook, setGateLook] = useState('');
  const [home, setHome] = useState(first);
  const [view, setView] = useSaved<View>('view', { t: 'videos' });
  const [sort, setSort] = useSaved<Sort>('sort', { by: 'added', desc: true, seed: 1 });
  const [size, setSize] = useSaved('size', 260);
  const [mode, setMode] = useSaved<Mode>('mode', 'grid');
  /** Everything in sight plays its preview (Wall.tsx). */
  const [wall, setWall] = useSaved('wall', false);
  const [playing, setPlaying] = useState(false);
  /** A folder shows what's in its subfolders too, except in those left out. */
  const [deep, setDeep] = useSaved('subs', true);
  const [leftOut, setLeftOut] = useSaved<number[]>('leftOut', []);
  const out = useMemo(() => new Set(leftOut), [leftOut]);
  const [theme, saveTheme] = useSaved('theme', 'dark');
  const [look, setLook] = useState(() => startLook(theme));
  const [tree, setTree] = useSaved<number[]>('tree', []);
  const [filter, setFilter] = useState<Filter>(NO_FILTER);
  const [filters, setFilters] = useState(false);
  const [search, setSearch] = useState('');
  const [focus, setFocus] = useState(-1);
  const [detail, setDetail] = useState<number | null>(null);
  const [menu, setMenu] = useState<{ e: Entry; x: number; y: number } | null>(null);
  const [viewer, setViewer] = useState<{ rows: Row[]; start: number; show?: boolean } | null>(null);
  const [editing, setEditing] = useState<Row | null>(null);
  /** A video that's being cut, and videos that may become one. */
  const [cutting, setCutting] = useState<Row | null>(null), [joining, setJoining] = useState<Row[]>([]);
  /** What wasn't saved the last time: asked about, and gone on with. */
  const [kept, setKept] = useState<Kept | null>(null), [goOn, setGoOn] = useState<Kept | null>(null), askedKept = useRef(false);
  /** Videos open in the player, which keeps them while you're here. */
  const [tabs, setTabs] = useState<Tab[]>([]);
  const [shapes, setShapes] = useState(0), reshape = useRef(0);
  const [saving, setSaving] = useState<{ id?: number; name: string; rule: Rule } | null>(null);
  /** The menu for right-clicking anywhere that isn't a file, or the list of worlds. */
  const [places, setPlaces] = useState<{ x: number; y: number; worlds?: boolean } | null>(null);
  const [smartMenu, setSmartMenu] = useState<{ s: Smart; x: number; y: number } | null>(null);
  const [taps, setTaps] = useSaved<Taps>('clicks', firstTaps);
  const [compare, setCompare] = useState<number[]>([]);
  const [moving, setMoving] = useState<Row[]>([]);
  const [deleting, setDeleting] = useState<Row[]>([]);
  const tapped = useRef({ at: 0, x: 0, y: 0, id: 0 });
  const [asking, setAsking] = useState(false);
  /** "Close and lock" waits for this. `may`: closing without waiting is possible. */
  const [closing, setClosing] = useState<{ what: string; may: boolean } | null>(null);
  const [wrong, setWrong] = useState('');
  const find = useRef<HTMLInputElement>(null);
  const timer = useRef(0);

  const say = useCallback((t: unknown) => { setToast(said(t)); clearTimeout(timer.current); timer.current = window.setTimeout(() => setToast(''), 5000); }, []);
  // Tags follow a moment after the files, so a big library is on screen right away.
  // `era` counts the times F9 was pressed: what was asked for before that isn't shown after it.
  const tagged = useRef(0), era = useRef(0);
  const freshTags = useCallback(() => { tagged.current = Date.now(); const now = era.current; return loadTags().then((t) => setLib((l) => l && now === era.current ? { ...l, ...t } : l), say); }, []);
  const reload = useCallback(async () => {
    try {
      const now = era.current, l = await loadLibrary();
      if (now !== era.current) return;
      setLib((old) => (old && old.locked === l.locked ? { ...l, tags: old.tags, tagById: old.tagById, low: old.low, at: old.at, ids: old.ids, edits: old.edits } : l));
      freshTags();
    } catch (e) { say(e); }
  }, []);
  useLayoutEffect(() => {
    document.documentElement.dataset.theme = look;
    invoke('title_bar', { color: getComputedStyle(document.body).backgroundColor.match(/\d+/g)!.map(Number) }).catch(say);
  }, [look]);
  const setTheme = (t: string) => { saveTheme(t); setLook(lookFor(t)); };
  /** The gate falls shut, quickly. */
  const shutGate = async () => {
    setSlam(true); setGate('open');
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    setGate('shut');
    await new Promise((r) => setTimeout(r, 240));
  };
  const travelling = useRef(false);
  /** To another world from the home page: its gate closes in front of you and opens on the new place. */
  const travel = async (t: string) => {
    if (travelling.current) return;
    if (still()) return setTheme(t);
    travelling.current = true;
    saveTheme(t);
    const next = lookFor(t);
    flushSync(() => setGateLook(next));
    await shutGate();
    setLook(next); setGateLook('');
    await new Promise((r) => setTimeout(r, 450));
    setSlam(false); setGate('open');
    await new Promise((r) => setTimeout(r, 1300));
    setGate(''); travelling.current = false;
  };

  /** Hizou was started with --settings, as the Seikatsu hub does, or was open already and got told. */
  const askedForSettings = async () => {
    if (!(await invoke<boolean>('wants_settings'))) return;
    setViewer(null); setEditing(null); setCutting(null); setJoining([]); setCompare([]); setPlaces(null); setMenu(null); setDetail(null); setPicked(new Set()); setFocus(-1); setSearch('');
    setHome(false); setView({ t: 'settings' });
  };

  const closeAndLock = () => { invoke('close_lock').catch(say); };
  /** Not closing after all. Covers go on where they were. */
  const stay = async () => { await invoke('close_lock_answer', { now: false }); await new Promise((r) => setTimeout(r, 500)); if (await invoke<number>('make_media').catch(() => 0)) await reload(); };

  /** Checks the folders, then fills in covers and previews. */
  const scan = useCallback(async (loud: boolean) => {
    try {
      const s = await invoke<{ added: number; moved: number; missing: number; back: number; changed: number; offline: string[]; remap: boolean }>('scan');
      const news = [s.added && trn('{n} new files', s.added), s.moved && trn('{n} moved', s.moved), s.back && trn('{n} back', s.back), s.missing && trn('{n} missing', s.missing), s.offline.length && trn('{n} folders not connected', s.offline.length)].filter(Boolean).join(', ');
      if (news || loud) say(news ? tr('Library checked: {news}.', { news }) : tr('Library checked. Nothing has changed.'));
      if (loud || s.added || s.moved || s.missing || s.back || s.changed) await reload();
      // A drive that was slow to answer when Hizou started. Its pictures show once the page has loaded again.
      if (s.remap && !busyNow.current) { if (news) sessionStorage.setItem('hizou.note', tr('Library checked: {news}.', { news })); return await invoke('remap'); }
      if (s.remap) say(tr('A drive is connected now. Open Hizou again to see its images full size.'));
      if (await invoke<number>('make_media')) await reload();
    } catch (e) { say(e); }
  }, []);

  const vaultDone = (d: VaultDone) => {
    const news = vaultNews(d);
    if (d.sum?.failed) setTrouble(d); else if (news) say(news);
    // Something new to make a cover of. Also when nothing came of it: the covers that made way for it go on.
    if (d.what === 'cut' || d.what === 'cut-over') { edited(); return; }
    if (d.what !== 'tidy' && d.what !== 'check' && d.what !== 'backup' && d.what !== 'off') reload();
  };
  /** Something may have gone on, or ended, behind shut gates. */
  const askVault = () => { invoke<{ running: VaultJob; last: VaultDone | null }>('vault_status').then((s) => { setVault(s.running); if (s.last) vaultDone(s.last); }, () => {}); };

  useEffect(() => {
    const off = [
      listen<Job>('job', (e) => setJob(e.payload)),
      listen<VaultJob>('vault', (e) => setVault(e.payload)),
      listen<VaultDone>('vault-done', (e) => { setVault(null); vaultDone(e.payload); }),
      listen<any[][]>('rows', (e) => setLib((l) => l && patch(l, e.payload))),
      listen<number[][]>('covers', (e) => { if (newCovers(e.payload)) { clearTimeout(reshape.current); reshape.current = window.setTimeout(() => setShapes((n) => n + 1), 500); } }),
      listen<Update>('update', (e) => setUpdate(e.payload)),
      listen<TaggerNow>('tagger', (e) => { setTagger(e.payload); if (e.payload.phase === 'tagging' && e.payload.done && Date.now() - tagged.current > 60000) freshTags(); }),
      listen('tags', reload),
      listen<Tab[]>('player-tabs', (e) => setTabs(e.payload)),
      listen<boolean>('player-open', (e) => setPlaying(e.payload)),
      // Closing: the gate falls shut first, unless there's nobody to see it. Hizou closes by itself if this hangs.
      listen('closing', async () => { if (!still() && localStorage.getItem('hizou.home') !== 'false' && !document.hidden && !document.querySelector('.wg')) await shutGate(); invoke('close_now'); }),
      listen<{ what: string; may: boolean } | null>('leaving', (e) => setClosing(e.payload)),
      listen<string>('notice', (e) => say(e.payload)),
      // Asked while the gates are shut: it's looked at again once they open.
      listen('settings', () => askedForSettings().catch(() => {})),
      listen<boolean>('locked', (e) => { era.current++; if (e.payload) { setShut(true); setAsking(false); setToast(''); } setLib((l) => (e.payload || l?.hasPin ? null : l)); setViewer(null); setEditing(null); setCutting(null); setJoining([]); setKept(null); setGoOn(null); setStoring([]); setOuting([]); setAsked(null); setFolderMenu(null); setSaving(null); setSmartMenu(null); setPlaces(null); setDetail(null); setMenu(null); setSearch(''); setFilter(NO_FILTER); setPicked(new Set()); setCompare([]); setMoving([]); setDeleting([]); setTrouble(null); setClosing(null); setPast([]); setView({ t: 'videos' }); setHome(localStorage.getItem('hizou.home') !== 'false'); if (!e.payload) reload(); }),
    ];
    (async () => {
      const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
      let ready = Promise.resolve<unknown>(0);
      const needs = await invoke<boolean>('gate_shut'), doors = first || needs;
      if (doors) {
        if (needs) { setShut(true); setGate('shut'); }
        // Hizou is on screen at once, doors shut, while the library loads behind them.
        await Promise.race([document.fonts.ready.then(() => new Promise(requestAnimationFrame)), wait(300)]);
        await invoke('show_main');
        invoke('warm_player').catch(say);
        ready = wait(still() ? 0 : 750);
        if (needs) await new Promise<void>((r) => { entered.current = r; });
      }
      invoke<Update>('update_status').then(setUpdate, say);
      invoke<Tab[]>('tabs_open').then(setTabs, say);
      askVault();
      try {
        const none = await invoke<boolean>('is_empty');
        setEmpty(none);
        const loaded = none ? null : (async () => { await reload(); sessionStorage.setItem('hizou.in', '1'); await askedForSettings(); })();
        // The hall needs no library to be drawn, so the gate doesn't wait for a big one: its counts follow.
        await Promise.all([ready, doors ? null : loaded, new Promise(requestAnimationFrame)]);
        if (doors) { setGate('open'); await wait(still() ? 50 : 1300); setGate(''); } else { await invoke('show_main'); invoke('warm_player').catch(say); }
        await loaded;
        const note = sessionStorage.getItem('hizou.note');
        if (note) { sessionStorage.removeItem('hizou.note'); say(note); }
        if (!none) scan(false);
        if (await invoke<boolean>('problem_crashed').catch(() => false)) say(tr('Hizou ended without closing the last time. Problems, at the bottom of the settings, says more.'));
      } finally { setGate(''); }
    })().catch(say);
    return () => off.forEach((p) => p.then((f) => f()));
  }, []);

  /** The password was right. */
  const comeIn = async () => {
    setShut(false);
    // Hizou is still starting, and goes on from here.
    if (entered.current) { entered.current(); entered.current = undefined; return; }
    const now = era.current;
    setSlam(false); setGate('shut');
    reload(); invoke<Update>('update_status').then(setUpdate, say); askedForSettings().catch(say); askVault();
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    setGate('open');
    await new Promise((r) => setTimeout(r, still() ? 50 : 1300));
    if (now === era.current) setGate('');
  };

  const go = (v: View) => {
    if (viewKey(v) === viewKey(view)) return;
    setPast([...past.slice(-50), view]); way.current = 1;
    setView(v); setFocus(-1); setSearch(''); setPicked(new Set());
  };
  const favorite = (r: Row) => { if (!r.fav) hearts(); invoke('set_favorite', { item: r.item, on: !r.fav }).catch(say); };
  const back = () => {
    if (!past.length) return;
    way.current = -1;
    setView(past[past.length - 1]); setPast(past.slice(0, -1)); setFocus(-1); setSearch(''); setPicked(new Set());
  };
  const way = useRef(0), body = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => { if (way.current && !home) slide(body.current, way.current); way.current = 0; }, [viewKey(view)]);
  const pickSort = (by: SortKey) => setSort({ by, desc: sort.by === by ? !sort.desc : by !== 'name', seed: Date.now() % 1e9 });

  // A leading minus is for leaving a tag out, not for names.
  const typed = useDeferredValue(search.startsWith('-') ? '' : search);
  const browsing = !['stats', 'settings', 'tags', 'duplicates', 'bin'].includes(view.t);
  const list = useMemo(() => (lib && browsing ? entries(lib, view, sort, filter, typed, deep, deep ? out : undefined) : []), [lib, view, sort, filter, typed, deep, out]);
  const byId = useMemo(() => new Map(lib?.rows.map((r) => [r.id, r])), [lib]);
  // An edited picture: the viewer shows it as it is now.
  useEffect(() => { setViewer((v) => (v && v.rows.some((r) => byId.get(r.id) && byId.get(r.id) !== r) ? { ...v, rows: v.rows.map((r) => byId.get(r.id) ?? r) } : v)); }, [byId]);
  /** After a picture was edited or an earlier version brought back: its new cover is made. */
  const edited = async () => {
    await reload();
    // Covers of other files may be in the making. Those don't include this one, so it's asked again until they're done.
    for (;;) {
      const made = await invoke<number>('make_media').catch((e) => (/still busy/.test(String(e)) ? null : 0));
      if (made) await reload();
      if (made !== null) return;
      await new Promise((r) => setTimeout(r, 700));
    }
  };
  // The file you're on stays the one you're on when the list changes around it: keys like Delete go by this.
  const before = useRef(list);
  useLayoutEffect(() => {
    const was = before.current[focus];
    before.current = list;
    if (was && !(list[focus] && same(was, list[focus]))) setFocus(list.findIndex((e) => same(was, e)));
  }, [list]);

  /** Loading the page again now would close something. */
  const busyNow = useRef(false);
  busyNow.current = !!kept || !home && (!!viewer || !!cutting || joining.length > 0 || !!detail || !!search || !!menu || compare.length > 0 || picked.size > 0 || moving.length > 0 || deleting.length > 0 || view.t !== 'videos');
  /** Hizou ended in the middle of an edit: the next start asks once, and so does opening what was locked. */
  const askKept = () => { invoke<Kept | null>('kept_edit').then((k) => setKept(k), () => {}); };
  useEffect(() => {
    if (!lib) { askedKept.current = false; return; }
    if (askedKept.current || shut || gate || asking || closing || editing || cutting || joining.length || viewer) return;
    askedKept.current = true; askKept();
  }, [lib, shut, gate, asking, closing, editing, cutting, joining, viewer]);
  const keptRows = kept ? kept.files.flatMap((id) => byId.get(id) ?? []) : [];
  const goOnWith = (k: Kept) => {
    setKept(null); setGoOn(k); setHome(false);
    if (k.kind === 'picture') setEditing(keptRows[0]); else if (k.kind === 'cut') setCutting(keptRows[0]); else setJoining(keptRows);
  };
  const compared = compare.flatMap((id) => byId.get(id) ?? []).filter((r) => !r.missing);
  const openRow = (r: Row, from?: number, place: 'front' | 'behind' = 'front') => {
    if (!lib) return;
    if (r.missing) return say(tr("This file isn't on disk any more. Its history is kept."));
    const same = list.flatMap((e) => (e.row && e.row.video === r.video && !e.row.missing ? [e.row] : []));
    const queue = same.some((x) => x.id === r.id) ? same : [r];
    if (r.video) invoke('play', { queue: queue.map((x) => x.id), at: queue.findIndex((x) => x.id === r.id), from, place }).catch(say);
    else {
      const rows = view.t === 'folder' ? inPageOrder(lib, queue) : queue;
      setViewer({ rows, start: rows.findIndex((x) => x.id === r.id) });
    }
  };
  /** Something at random: from what's on the page, or from everything. Videos first, as that's what's hard to choose. */
  const surprise = () => {
    if (!lib) return;
    const here = home || !browsing ? [] : list.flatMap((e) => (e.row && !e.row.missing ? [e.row] : []));
    const all = here.length ? here : lib.rows.filter((r) => r.main && !r.missing), videos = all.filter((r) => r.video), from = here.length || !videos.length ? all : videos;
    const fresh = from.filter((r) => !lately.current.includes(r.id)), pool = fresh.length ? fresh : from, r = pool[Math.floor(Math.random() * pool.length)];
    if (!r) return say(tr('There is nothing to open yet.'));
    lately.current = [...lately.current.slice(-50), r.id];
    setHome(false); setFocus(here.length ? list.findIndex((e) => e.row?.id === r.id) : -1);
    openRow(r);
  };
  const lately = useRef<number[]>([]);
  const slideshow = () => {
    const pics = list.flatMap((e) => (e.row && !e.row.video && !e.row.missing && (!picked.size || picked.has(e.row.id)) ? [e.row] : []));
    if (pics.length) setViewer({ rows: pics, start: Math.max(0, pics.findIndex((r) => r.id === list[focus]?.row?.id)), show: true });
  };
  const moreLike = (r: Row) => { if (lib && tagsOf(lib, r.item).length) { setFilter(NO_FILTER); go({ t: 'like', id: r.item }); } else say(tr('More like this goes by tags, and this one has none yet. Tag your library on the Tags page.')); };
  const saveSmart = (s: NonNullable<typeof saving>) => invoke<number>('save_smart', { id: s.id ?? null, name: s.name, rule: JSON.stringify(s.rule) }).then(async (id) => {
    setSaving(null); await reload();
    if (s.id == null) { setFilter(NO_FILTER); go({ t: 'smart', id }); }
  }, say);
  const acts: Acts = {
    open: (i) => { const e = list[i]; if (!e) return; if (e.folder) go({ t: 'folder', id: e.folder.id }); else { setFocus(i); openRow(e.row); } },
    behind: (i) => { const r = list[i]?.row; if (r?.video) openRow(r, undefined, 'behind'); },
    tap: (i, x, y) => {
      const r = list[i]?.row, last = tapped.current, now = performance.now();
      // Details opening can move things, so a double-click opens what its first click was on.
      if (now - last.at < 450 && Math.abs(x - last.x) < 6 && Math.abs(y - last.y) < 6) { const was = byId.get(last.id); last.at = 0; if (was) openRow(was); return; }
      const open = !r || taps[r.video ? 'video' : 'image'] === 'open';
      // Opened at once: the second half of a double-click mustn't land on whatever is there now.
      tapped.current = { at: now, x, y, id: open ? -1 : r.id };
      if (open) return acts.open(i);
      setFocus(i); setDetail(r.id);
    },
    drag: (i) => { const r = list[i]?.row; if (r) invoke('drag_out', { files: (picked.has(r.id) ? chosen() : [r]).map((x) => x.id) }).catch(say); },
    info: (i) => { const r = list[i]?.row; if (r) { setFocus(i); setDetail(detail === r.id ? null : r.id); } },
    menu: (i, x, y) => { setFocus(i); setMenu({ e: list[i], x, y }); },
    pick: (i, range) => {
      const next = new Set(picked), id = list[i]?.row?.id;
      if (id == null) return;
      if (range && focus >= 0) for (let k = Math.min(i, focus); k <= Math.max(i, focus); k++) { const r = list[k]?.row; if (r) next.add(r.id); }
      else if (!next.delete(id)) next.add(id);
      setPicked(next); setFocus(i);
    },
  };
  /** What keys and menus work on: the selection, or else the file you're on. */
  const chosen = (): Row[] => (picked.size ? [...picked].flatMap((id) => byId.get(id) ?? []) : [list[focus]?.row ?? (detail != null ? byId.get(detail) : undefined)].flatMap((r) => r ?? [])).filter((r) => !r.missing);
  const inTabs = (rows: Row[]) => { for (const r of rows) openRow(r, undefined, 'behind'); setPicked(new Set()); };
  const copy = (rows: Row[]) => { if (rows.length) invoke<number>('copy_files', { files: rows.map((r) => r.id) }).then((n) => say(trn('Copied {n} files. Paste them anywhere.', n)), say); };
  const again = (rows: Row[]) => invoke('tag_again', { items: [...new Set(rows.map((r) => r.item))] }).then(() => say(trn('Tagging {n} files again.', rows.length)), say);
  const changedFiles = () => { setPicked(new Set()); reload(); };
  const pictures = (rows: Row[]) => rows.length > 1 && rows.length < 5 && rows.every((r) => !r.video);
  const savingCut = () => say(tr('Saving the new video. You can go on meanwhile.'));
  const allVideos = (rows: Row[]) => rows.length > 1 && rows.length <= MOST_TABS && rows.every((r) => r.video);
  /** Says itself what went wrong. True if it's saved. */
  const tagItems = async (items: number[], name: string, on: boolean) => {
    try {
      const id = await invoke<number>('tag_items', { items, name, on });
      if (lib?.tagById.get(id)?.blocked === false) setLib((l) => l && retag(l, items, id, on)); else await freshTags();
      return true;
    } catch (e) { say(e); return false; }
  };
  const pickedItems = useMemo(() => [...new Set([...picked].flatMap((id) => byId.get(id)?.item ?? []))], [picked, byId]);
  const pickedTags = useMemo(() => {
    if (!lib || !pickedItems.length) return [];
    const n = new Map<number, number>();
    for (const i of pickedItems) for (const t of Array.from(tagsOf(lib, i))) n.set(t, (n.get(t) ?? 0) + 1);
    return [...n].flatMap(([id, count]) => { const t = lib.tagById.get(id); return t ? [{ ...t, n: count }] : []; });
  }, [lib, pickedItems]);
  const tagPicked = (name: string, on: boolean) => { setTagText(['', '']); tagItems(pickedItems, name, on).then((saved) => saved && say(on ? trn('Added {name} to {n} files.', pickedItems.length, { name }) : trn('Removed {name} from {n} files.', pickedItems.length, { name }))); };
  const ofFolder = (f: Folder): MenuItem[] => (lib ? folderActs(lib, f, setAsked, reload, say, () => { if (view.t === 'folder' && view.id === f.id) go(f.parent == null ? { t: 'folders' } : { t: 'folder', id: f.parent }); }, () => say(tr('Set a PIN first, in the settings under Private folders.'))) : []);
  const menuItems = (e: Entry): MenuItem[] => {
    if (e.folder) return [{ icon: 'folder', label: tr('Open'), run: () => go({ t: 'folder', id: e.folder.id }) }, ...ofFolder(lib?.folders.get(e.folder.id) ?? e.folder)];
    const r = byId.get(e.row.id) ?? e.row;
    const some = picked.has(r.id) ? chosen() : [r].filter((x) => !x.missing), n = some.length, all = n > 1;
    // Windows and other programs can't do anything with a file that's only in the vault.
    const only = r.sealed === 2, inVault = some.some((x) => x.sealed === 2), own = !!lib && some.length > 0 && some.every((x) => stored(lib, x));
    return [
      { icon: 'play', label: r.video ? (r.resume > 5 ? tr('Resume') : tr('Play')) : tr('Open'), keys: 'Enter', run: () => openRow(r) },
      ...(r.video && !all ? [{ icon: 'tabs', label: tr('Open in a tab for later'), keys: 'Middle-click', run: () => openRow(r, undefined, 'behind') }] as MenuItem[] : []),
      ...(allVideos(some) ? [{ icon: 'tabs', label: trn('Open {n} videos in tabs', some.length), run: () => inTabs(some) }] as MenuItem[] : []),
      ...(r.video ? [{ icon: 'undo', label: tr('Play from the start'), run: () => openRow(r, 0) }, ...(only ? [] : [{ icon: 'external', label: tr('Open in Dōga'), run: () => invoke('open_doga', { file: r.id }).catch(say) }])] as MenuItem[] : []),
      '-',
      { icon: 'info', label: tr('Details'), keys: 'I', run: () => setDetail(r.id) },
      ...(pictures(some) ? [{ icon: 'columns', label: trn('Compare {n} images', some.length), run: () => setCompare(some.map((x) => x.id)) }] as MenuItem[] : []),
      ...(r.video && !r.missing && !all ? [{ icon: 'cut', label: tr('Trim and cut…'), run: () => setCutting(r) }] as MenuItem[] : []),
      ...(allVideos(some) ? [{ icon: 'join', label: trn('Join {n} videos…', some.length), run: () => setJoining(some) }] as MenuItem[] : []),
      { icon: 'spark', label: tr('More like this'), run: () => moreLike(r) },
      { icon: r.fav ? 'heart-on' : 'heart', label: r.fav ? tr('Remove from favorites') : tr('Add to favorites'), run: () => favorite(r) },
      { icon: 'plus', label: tr('Add one to the O-count'), run: () => invoke('count_o', { item: r.item, up: true }).catch(say) },
      { icon: 'check', label: picked.has(r.id) ? tr('Unselect') : tr('Select'), keys: 'Ctrl+click', run: () => acts.pick(list.findIndex((x) => same(x, e)), false) },
      '-',
      { icon: 'folder', label: tr('Go to its folder'), run: () => go({ t: 'folder', id: r.folder }) },
      ...(only ? [] : [{ icon: 'external', label: tr('Show in File Explorer'), run: () => invoke('show_in_folder', { file: r.id }).catch(say) }] as MenuItem[]),
      ...(some.length ? ['-', inVault ? { icon: 'downward', label: all ? trn('Save copies of {n} files…', n) : tr('Save a copy…'), run: () => saveCopies(some, say) } : { icon: 'copy', label: all ? trn('Copy {n} files', n) : tr('Copy'), keys: 'Ctrl+C', run: () => copy(some) },
        ...(!r.video && !all ? [{ icon: 'image', label: tr('Copy as a picture'), run: () => invoke('copy_picture', { file: r.id }).then(() => say(tr('Copied. Paste it into a drawing app.')), say) }] : []),
        ...(inVault ? [] : [{ icon: 'folder', label: all ? trn('Move {n} files to…', n) : tr('Move to…'), run: () => setMoving(some) }]),
        { icon: 'lock', label: own ? all ? trn('Move {n} files to another folder…', n) : tr('Move to another folder…') : all ? trn('Move {n} files to the vault…', n) : tr('Move to the vault…'), run: () => (lib?.sealed ? setStoring(some) : say(tr('That needs Maximum security, which you can turn on in the settings.'))) },
        ...(own ? [{ icon: 'external', label: all ? trn('Take {n} files out of the vault…', n) : tr('Take out of the vault…'), run: () => setOuting(some) }, ...(all ? [] : [{ icon: 'text', label: tr('Rename…'), run: () => setAsked({ what: 'file', row: r }) }])] as MenuItem[] : []), { icon: 'tag', label: all ? trn('Tag {n} files again', n) : tr('Tag again'), run: () => again(some) },
        { icon: 'trash', label: all ? trn('Delete {n} files', n) : tr('Delete'), keys: 'Del', run: () => setDeleting(some) }] as MenuItem[] : []),
    ];
  };

  const addFolder = async () => {
    const paths = await pickFolder({ directory: true, multiple: true, title: tr('Add folders to Hizou') });
    let added = 0;
    for (const path of paths ?? []) await invoke<string | null>('add_root', { path }).then((was) => { added++; if (was) sessionStorage.setItem('hizou.note', tr('Hizou knew this folder from another place, so everything Hizou knew about it came along.')); }, say);
    // The page reloads so the new folders' pictures can be shown; looking through them starts from there.
    if (added) invoke('remap').catch(say);
  };
  const lock = () => (lib?.locked ? setAsking(true) : invoke('lock').then(() => { setView({ t: 'videos' }); setPast([]); setDetail(null); reload(); }, say));
  const checkUpdate = () => { say(tr('Checking for updates…')); invoke<Update>('check_update').then((u) => { setUpdate(u); say(u.ready ? tr('Hizou {ready} is ready to install.', { ready: u.ready }) : tr('Hizou {current} is the newest version.', { current: u.current })); }, say); };
  const placeItems = ({ x, y, worlds }: NonNullable<typeof places>): MenuItem[] => {
    if (worlds) return [...Object.entries<string>(WORLDS).map(([id, name]): MenuItem => ({ icon: theme === id ? 'check' : 'image', label: name, run: () => travel(id) })), '-', { icon: theme === SURPRISE ? 'check' : 'undo', label: tr('A different one every time'), run: () => travel(SURPRISE) }];
    const to = (icon: IconName, label: string, v: View): MenuItem => ({ icon: !home && view.t === v.t ? 'check' : icon, label, run: () => {
      if (!home || still()) { setHome(false); return go(v); }
      // From the home page it's a walk, like through a door (styles/home.css).
      document.documentElement.style.setProperty('--door', `${x}px ${y}px`);
      document.startViewTransition(() => flushSync(() => { go(v); setHome(false); }));
    } });
    return [
      ...(home ? [] : [{ icon: 'grid', label: tr('Home'), run: () => setHome(true) }] as MenuItem[]),
      to('settings', tr('Settings'), { t: 'settings' }), to('twins', tr('Duplicates'), { t: 'duplicates' }), to('trash', tr('Bin'), { t: 'bin' }), to('chart', tr('Stats'), { t: 'stats' }), '-',
      ...NAV.map(([t, icon, name]) => to(icon, name, { t } as View)), to('folder', tr('Folders'), { t: 'folders' }), '-',
      { icon: 'dice', label: tr('Surprise me'), keys: 'R', run: surprise },
      { icon: 'image', label: tr('Change world…'), run: () => setPlaces({ x, y, worlds: true }) },
      { icon: 'plus', label: tr('Add folders…'), run: addFolder }, '-',
      update?.ready ? { icon: 'downward', label: tr('Update to {ready}', { ready: update.ready }), run: () => invoke('install_update').catch(say) } : { icon: 'downward', label: tr('Check for updates'), run: checkUpdate },
      ...(lib?.hasGate ? [{ icon: 'gate', label: tr('Shut the gates'), run: () => invoke('gate_close') }] as MenuItem[] : []),
      ...(lib?.hasGate || lib?.hasPin ? [{ icon: 'close', label: tr('Close and lock'), run: closeAndLock }] as MenuItem[] : []),
      ...(lib?.hasPin ? [{ icon: 'lock', label: lib.locked ? tr('Unlock private folders') : tr('Lock'), run: lock }] as MenuItem[] : []),
    ];
  };
  useEffect(() => {
    // Files, tags and collections have their own menus, and those have had their turn by now.
    const right = (e: MouseEvent) => {
      if (e.defaultPrevented || shut || !lib || empty || gate || viewer || compared.length > 1 || (e.target as HTMLElement).closest('input,textarea,.hz-cover')) return;
      e.preventDefault(); setPlaces({ x: e.clientX, y: e.clientY });
    };
    document.addEventListener('contextmenu', right);
    return () => document.removeEventListener('contextmenu', right);
  });
  const afterImport = async () => { await invoke('remap'); };

  /** A tab whose file is gone or hidden isn't shown. */
  const here = tabs.flatMap((t) => { const row = byId.get(t.file); return row && !row.missing ? [{ ...t, row }] : []; });
  /** It's there at once, and the player hears of it. Tabs that aren't shown keep their places too. */
  const moveTab = (id: number, to: number) => { const from = tabs.findIndex((t) => t.id === id), at = tabs.findIndex((t) => t.id === here[to]?.id); if (from < 0 || at < 0) return; setTabs(moved(tabs, from, at)); invoke('tab_move', { id, to: at }).catch(say); };
  const showTab = (t: Tab) => invoke('tab_show', { id: t.id }).then(() => setHome(false), say);

  // A video is open, and the keyboard came to the page under it: it goes back to the player at once.
  useEffect(() => {
    if (!playing || cutting) return;
    const give = () => { invoke('player_keys', { key: null }).catch(() => {}); };
    addEventListener('focus', give);
    return () => removeEventListener('focus', give);
  }, [playing, !!cutting]);

  useEffect(() => {
    /** A picture, a comparison or a question is in front of the library. */
    const covered = () => !!viewer || compared.length > 1 || !!document.querySelector('.hz-cover');
    const key = (e: KeyboardEvent) => {
      if (e.key === 'F9') { e.preventDefault(); invoke('hide'); }
      else if (playing && !cutting) { e.preventDefault(); const k = playerKey(e); if (k) invoke('player_keys', { key: k }).catch(say); }
      else if (shut) { if (e.ctrlKey && !['a', 'v', 'x', 'z'].includes(e.key)) e.preventDefault(); }
      else if (e.ctrlKey && e.key === 'f') { e.preventDefault(); if (!covered()) find.current?.select(); }
      else if (e.ctrlKey && e.key === 'a' && list.length && !(e.target as HTMLElement).closest('input,textarea,.hz-cover') && !viewer && compared.length < 2) { e.preventDefault(); setPicked(new Set(list.flatMap((x) => x.row?.id ?? []))); }
      else if (e.ctrlKey && e.key === 'c' && browsing && !viewer && compared.length < 2 && !(e.target as HTMLElement).closest('input,textarea,.hz-cover') && !String(getSelection())) { e.preventDefault(); copy(chosen()); }
      else if (e.ctrlKey && e.key === 'Tab') { e.preventDefault(); if (here.length && !e.repeat && !viewer && !document.querySelector('.hz-cover')) showTab(here.find((t) => t.on) ?? here[0]); }
      else if (e.ctrlKey && e.shiftKey && (e.key === 'T' || e.key === 't')) { e.preventDefault(); if (!e.repeat && !document.querySelector('.hz-cover')) reopen(say); }
      else if (e.ctrlKey && !e.altKey && /^[1-9]$/.test(e.key)) { e.preventDefault(); const t = e.key === '9' ? here[here.length - 1] : here[+e.key - 1]; if (t && !e.repeat && !viewer && !document.querySelector('.hz-cover')) showTab(t); }
      else if (e.altKey && e.key === 'ArrowLeft') { e.preventDefault(); if (!covered()) back(); }
      else if (['F5', 'F3', 'F7'].includes(e.key) || (e.ctrlKey && ['r', 'p', 'g', 'j', 'u'].includes(e.key))) e.preventDefault(); // browser keys
      else if (!(e.target as HTMLElement).closest('input,select,textarea,.hz-cover') && !viewer && !menu && compared.length < 2 && !document.querySelector('.hz-cover')) {
        if (e.key === 'Delete' && browsing) { const rows = chosen(); if (rows.length) setDeleting(rows); }
        if ((e.key === 'r' || e.key === 'R') && browsing && !e.ctrlKey && !e.altKey) surprise();
        if ((e.key === 'w' || e.key === 'W') && browsing && mode !== 'list' && !e.ctrlKey && !e.altKey) setWall(!wall);
        if (e.key === 'Backspace') back();
        if (e.key === 'Escape') { if (picked.size) setPicked(new Set()); else setDetail(null); }
      }
    };
    const mouse = (e: MouseEvent) => { if (e.button === 3) { e.preventDefault(); if (!viewer && !home && compared.length < 2) back(); } };
    addEventListener('keydown', key); addEventListener('mouseup', mouse);
    return () => { removeEventListener('keydown', key); removeEventListener('mouseup', mouse); };
  });

  const doors = (shut || gate) && <Gate open={!shut && gate === 'open'} slam={slam && !shut} look={gateLook || look} />;
  if (shut) return <>{doors}<Lock look={look} enter={comeIn} /></>;
  if (empty) return <>{doors}{<Welcome busy={!!job} after={afterImport} addFolder={addFolder} say={say} />}{job && <div className="hz-toast">{job.total > 0 ? tr('{what} {done} of {total}', { what: said(job.what), done: job.done, total: job.total }) : said(job.what)}</div>}{toast && !job && <div className="hz-toast">{toast}</div>}</>;
  if (!lib) return <>{doors}{home && <Home {...{ lib, update, setUpdate, go, say, surprise }} world={worldOf(look)} lit={gate !== 'shut' || slam} asking={asking} worlds={(x, y) => setPlaces({ x, y, worlds: true })} unlock={() => setAsking(true)} leave={() => setHome(false)} work="" />}{toast && <div className="hz-toast">{toast}</div>}</>;

  const folder = view.t === 'folder' ? lib.folders.get(view.id) : undefined;
  const trail: Folder[] = [];
  for (let f = folder; f; f = f.parent == null ? undefined : lib.folders.get(f.parent)) trail.unshift(f);
  const title = NAV.find((n) => n[0] === view.t)?.[2] ?? (view.t === 'stats' ? tr('Stats') : view.t === 'duplicates' ? tr('Duplicates') : view.t === 'bin' ? tr('Bin') : view.t === 'smart' ? lib.smart.find((s) => s.id === view.id)?.name : view.t === 'like' ? ((r) => (r ? tr('More like {name}', { name: label(r) }) : tr('More like this')))(lib.rows.find((r) => r.item === view.id && r.main)) : view.t === 'settings' ? tr('Settings') : view.t === 'collection' ? lib.collections.find((c) => c.id === view.id)?.name : view.t === 'tag' ? lib.tags.find((t) => t.id === view.id)?.name : '');
  const inFolders = view.t === 'folder' || view.t === 'folders';
  const filtering = JSON.stringify(filter) !== JSON.stringify(NO_FILTER);
  const files = list.filter((e) => e.row).length;
  const shown = detail != null && view.t !== 'settings' && view.t !== 'tags' && view.t !== 'bin' ? byId.get(detail) : undefined;
  const pinned = lib.tags.filter((t) => t.fav && t.n > 0);

  return (
    <>
    {doors}
    {home && <Home {...{ lib, update, setUpdate, go, say, surprise }} world={worldOf(look)} lit={gate !== 'shut' || slam} asking={asking || !!places} worlds={(x, y) => setPlaces({ x, y, worlds: true })} unlock={() => setAsking(true)} leave={() => setHome(false)}
      work={job ? said(job.what) + (job.total > 0 ? ` ${job.done.toLocaleString(lang)} / ${job.total.toLocaleString(lang)}` : '') : taggerText(tagger)} />}
    <div className="hz-app" {...(home ? { inert: '' } : {})}>
      <nav className="hz-side">
        <div className="hz-side-scroll">
          <button type="button" className="hz-nav hz-home" onClick={() => setHome(true)}><b aria-hidden="true">蔵</b><span>{tr('Home')}</span></button>
          {NAV.map(([t, icon, name]) => <button key={t} type="button" className={cx('hz-nav', view.t === t && 'on')} aria-current={view.t === t ? 'page' : undefined} onClick={() => go({ t } as View)}><Icon name={icon} /><span>{name}</span></button>)}
          {pinned.map((t) => <button key={t.id} type="button" className={cx('hz-nav hz-pinned', view.t === 'tag' && view.id === t.id && 'on')} aria-current={view.t === 'tag' && view.id === t.id ? 'page' : undefined} onClick={() => go({ t: 'tag', id: t.id })}><span>{t.name}</span><em>{t.n.toLocaleString(lang)}</em></button>)}
          <div className="hz-head"><button type="button" className={cx('hz-nav', view.t === 'folders' && 'on')} aria-current={view.t === 'folders' ? 'page' : undefined} onClick={() => go({ t: 'folders' })}><Icon name="folder" /><span>{tr('Folders')}</span></button>
            <IconButton icon="plus" label={tr('Add folders')} onClick={addFolder} /></div>
          {lib.top.map((f) => <Tree key={f.id} f={f} depth={0} view={view} go={go} menu={(f, x, y) => setFolderMenu({ f, x, y })} openIds={new Set(tree)} toggle={(id) => setTree(tree.includes(id) ? tree.filter((x) => x !== id) : [...tree, id])} />)}
          {lib.collections.length + lib.smart.length > 0 && <div className="hz-label">{tr('Collections')}</div>}
          {lib.smart.map((s) => <button key={'s' + s.id} type="button" className={cx('hz-nav', view.t === 'smart' && view.id === s.id && 'on')} aria-current={view.t === 'smart' && view.id === s.id ? 'page' : undefined} title={tr('Right-click to rename or delete')} onClick={() => { setFilter(NO_FILTER); go({ t: 'smart', id: s.id }); }}
            onContextMenu={(e) => { e.preventDefault(); setSmartMenu({ s, x: e.clientX, y: e.clientY }); }}><Icon name="spark" /><span>{s.name}</span></button>)}
          {lib.collections.map((c) => <button key={c.id} type="button" className={cx('hz-nav', view.t === 'collection' && view.id === c.id && 'on')} aria-current={view.t === 'collection' && view.id === c.id ? 'page' : undefined} onClick={() => go({ t: 'collection', id: c.id })}><Icon name="stack" /><span>{c.name}</span></button>)}
        </div>
        {job && <div className="hz-job"><span>{said(job.what)}{job.total > 0 && ` ${job.done.toLocaleString(lang)} / ${job.total.toLocaleString(lang)}`}</span><i style={{ width: job.total ? `${(job.done / job.total) * 100}%` : '100%' }} /></div>}
        {vault && <button type="button" className="hz-job" onClick={() => go({ t: 'settings' })}><span>{vaultText(vault)}</span><i style={{ width: `${vaultPart(vault)}%` }} /></button>}
        {tagger.phase && <button type="button" className="hz-job" onClick={() => go({ t: 'tags' })}><span>{taggerText(tagger)}</span><i style={{ width: `${(tagger.done / Math.max(1, tagger.total)) * 100}%` }} /></button>}
        <div className="hz-foot">
          {update?.ready && <button type="button" className="hz-nav hz-update" title={tr('Hizou closes, updates and opens again')} onClick={() => invoke('install_update').catch(say)}><Icon name="downward" /><span>{tr('Update to {ready}', { ready: update.ready })}</span></button>}
          <button type="button" className={cx('hz-nav', view.t === 'duplicates' && 'on')} aria-current={view.t === 'duplicates' ? 'page' : undefined} onClick={() => go({ t: 'duplicates' })}><Icon name="twins" /><span>{tr('Duplicates')}</span></button>
          <button type="button" className={cx('hz-nav', view.t === 'bin' && 'on')} aria-current={view.t === 'bin' ? 'page' : undefined} onClick={() => go({ t: 'bin' })}><Icon name="trash" /><span>{tr('Bin')}</span></button>
          <button type="button" className={cx('hz-nav', view.t === 'stats' && 'on')} aria-current={view.t === 'stats' ? 'page' : undefined} onClick={() => go({ t: 'stats' })}><Icon name="chart" /><span>{tr('Stats')}</span></button>
          <button type="button" className={cx('hz-nav', view.t === 'settings' && 'on')} aria-current={view.t === 'settings' ? 'page' : undefined} onClick={() => go({ t: 'settings' })}><Icon name="settings" /><span>{tr('Settings')}</span></button>
          {lib.hasGate && <button type="button" className="hz-nav" title={tr('Closes everything and asks for the password again')} onClick={() => invoke('gate_close')}><Icon name="gate" /><span>{tr('Shut the gates')}</span></button>}
          {lib.hasPin && <button type="button" className="hz-nav" onClick={lock}><Icon name="lock" /><span>{lib.locked ? tr('Unlock') : tr('Lock')}</span></button>}
          {(lib.hasGate || lib.hasPin) && <button type="button" className="hz-nav" title={tr("Waits for a safe end of what's running, locks the library and closes Hizou")} onClick={closeAndLock}><Icon name="close" /><span>{tr('Close and lock')}</span></button>}
        </div>
      </nav>
      <main className="hz-main">
        {here.length > 0 && <TabStrip lib={lib} tabs={here} show={showTab} move={moveTab} say={say} />}
        <header className="hz-bar">
          <IconButton icon="back" label={tr('Back')} disabled={!past.length} onClick={back} />
          <div className="hz-trail">{inFolders ? <Trail trail={trail} go={go} /> : <b>{title}</b>}
            {browsing && <span className="hz-n">{[list.length > files && many(list.length - files, 'folder'), (files > 0 || list.length === 0) && many(files, 'file')].filter(Boolean).join(', ')}</span>}</div>
          {browsing && <Search {...{ lib, filter }} setFilter={(f) => { setFilter(f); setFocus(-1); }} text={search} setText={(t) => { setSearch(t); setFocus(-1); }} where={folder?.name} inputRef={find} />}
        </header>
        {browsing && <div className="hz-tools">
          {view.t !== 'recent' && view.t !== 'like' && <><Pick label={tr('Sort by')} value={sort.by} options={SORTS} onChange={(by) => setSort({ by, desc: by !== 'name', seed: Date.now() % 1e9 })} />
            <IconButton icon={sort.by === 'random' ? 'undo' : sort.desc ? 'downward' : 'up'} label={sort.by === 'random' ? tr('Shuffle again') : sort.by === 'name' ? (sort.desc ? tr('Z to A') : tr('A to Z')) : /^(modified|created|added|played)$/.test(sort.by) ? (sort.desc ? tr('Newest first') : tr('Oldest first')) : sort.desc ? tr('Highest first') : tr('Lowest first')}
              onClick={() => setSort({ ...sort, desc: !sort.desc, seed: Date.now() % 1e9 })} /></>}
          {folder?.safe === 1 && <Button variant="ghost" icon="plus" onClick={() => setAsked({ what: 'new', folder })}>{tr('New folder')}</Button>}
          {folder && folder.kids.length > 0 && <><label className="hz-check"><input type="checkbox" checked={deep} onChange={(e) => setDeep(e.target.checked)} />{tr('Include subfolders')}</label>
            {deep && <Subs {...{ lib, folder, out }} setOut={(o) => { setLeftOut([...o]); setFocus(-1); }} />}</>}
          <span className="hz-gap" />
          {(filtering || typed.trim()) && view.t !== 'like' && view.t !== 'smart' && <Button variant="ghost" icon="spark" title={tr('Keeps this search in the sidebar. New files that match join by themselves.')} onClick={() => setSaving({ name: [typed.trim(), ...filter.tags.map((t) => lib.tagById.get(t)?.name)].filter(Boolean).join(', '), rule: { view, filter, search: typed, deep: true, out: deep ? leftOut : [] } })}>{tr('Save search')}</Button>}
          <IconButton icon="dice" label={tr('Surprise me (R)')} onClick={surprise} />
          {list.some((e) => e.row && !e.row.video) && <IconButton icon="play" label={tr('Slideshow')} onClick={slideshow} />}
          <Button variant="ghost" icon="filter" aria-expanded={filters} className={cx(filtering && 'hz-hot')} onClick={() => setFilters(!filters)}>{filtering ? tr('Filtered') : tr('Filter')}</Button>
          <div className="hz-layout">
            {mode !== 'list' && <input type="range" className="hz-size" min={140} max={460} step={10} value={size} aria-label={tr('Thumbnail size')} title={tr('Thumbnail size')} onChange={(e) => setSize(+e.target.value)} />}
            <IconButton icon="grid" label={tr('Grid: all the same size')} active={mode === 'grid'} onClick={() => setMode('grid')} /><IconButton icon="flow" label={tr('Flow: everything keeps its own shape')} active={mode === 'flow'} onClick={() => setMode('flow')} /><IconButton icon="list" label={tr('List')} active={mode === 'list'} onClick={() => setMode('list')} />
            {mode !== 'list' && <IconButton icon="wall" label={wall ? tr('Stop the wall (W)') : tr('Wall: every video in sight plays its preview (W)')} active={wall} onClick={() => setWall(!wall)} />}
          </div>
        </div>}
        {browsing && filters && <div className="hz-tools hz-filters">
          <Pick label={tr('Type')} value={filter.kind} options={{ all: tr('Any'), video: tr('Videos'), image: tr('Images') }} onChange={(kind) => setFilter({ ...filter, kind })} />
          <Pick label={tr('Played')} value={filter.played} options={{ all: tr('Any'), yes: tr('Played'), no: tr('Never played') }} onChange={(played) => setFilter({ ...filter, played })} />
          <Pick label={tr('Length')} value={filter.length} options={{ all: tr('Any'), short: tr('Under 5 min'), medium: tr('5 to 20 min'), long: tr('Over 20 min') }} onChange={(length) => setFilter({ ...filter, length })} />
          <Pick label={tr('Quality')} value={filter.quality} options={{ all: tr('Any'), 720: tr('720p and up'), 1080: tr('1080p and up'), 2160: '4K' }} onChange={(quality) => setFilter({ ...filter, quality: String(quality) })} />
          <Pick label={tr('Look')} value={filter.look} options={{ all: tr('Any'), art: tr('Drawn'), real: tr('Real') }} onChange={(look) => setFilter({ ...filter, look })} />
          <label className="hz-check"><input type="checkbox" checked={filter.missing} onChange={(e) => setFilter({ ...filter, missing: e.target.checked })} />{tr('Missing files')}</label>
          {filtering && <Button variant="ghost" onClick={() => setFilter(NO_FILTER)}>{tr('Clear')}</Button>}
        </div>}
        <div className="hz-body" ref={body}>
          {view.t === 'duplicates' ? <Duplicates {...{ lib, say }} busy={!!job} after={reload} compare={(r) => setCompare(r.map((x) => x.id))} open={openRow} /> : view.t === 'tags' ? <TagsPage {...{ lib, say }} now={tagger} refresh={freshTags} go={(id) => go({ t: 'tag', id })} /> : view.t === 'stats' ? <Stats lib={lib} say={say} open={(r) => setDetail(r.id)} />
            : view.t === 'bin' ? <div className="hz-binpage"><Bin Frame={InDialog} say={say} locked={lib.locked} changed={() => { reload(); scan(false); }} title={() => null} /></div> : view.t === 'settings' ? <Settings openBin={() => go({ t: 'bin' })} {...{ lib, theme, setTheme, addFolder, reload, say, update, setUpdate, atHome, setAtHome, taps, setTaps, vault }} busy={!!job} scan={() => scan(true)} after={afterImport} />
              : list.length ? <Browse {...{ lib, list, size, shapes, mode, sort, acts, focus, picked, wall }} calm={!playing && !home && !viewer && !cutting && !editing && compared.length < 2} setFocus={(i) => { setFocus(i); const r = list[i]?.row; if (detail != null && r) setDetail(r.id); }} place={viewKey(view)} onSort={pickSort} />
                : <div className="hz-none"><p>{typed || filtering ? tr('Nothing matches.') : view.t === 'favorites' ? tr('Nothing here yet. Right-click a video or image to add it.') : tr('Nothing here yet.')}</p></div>}
          {shown && <Details lib={lib} row={shown} tagItems={tagItems} favorite={favorite} like={moreLike} go={(id) => go({ t: 'tag', id })} say={say} onClose={() => setDetail(null)} play={(from) => openRow(shown, from)} edit={setEditing} cut={setCutting} edited={edited} rename={(r) => setAsked({ what: 'file', row: r })} />}
        </div>
        {browsing && picked.size > 0 && <div className="hz-picked"><b>{trn('{n} selected', picked.size)}</b>
          <TagBox className="hz-input" up fresh list={lib.tags} value={tagText[0]} onChange={(t) => setTagText([t, ''])} label={tr('Add a tag to the selected files')} placeholder={tr('Add a tag')} onPick={(n) => tagPicked(n, true)} />
          <TagBox className="hz-input" up list={pickedTags} value={tagText[1]} onChange={(t) => setTagText(['', t])} label={tr('Remove a tag from the selected files')} placeholder={tr('Remove a tag')} onPick={(n) => tagPicked(n, false)} />
          <span className="hz-gap" />{allVideos(chosen()) && <Button icon="join" onClick={() => setJoining(chosen())}>{tr('Join')}</Button>}{allVideos(chosen()) && <Button icon="tabs" onClick={() => inTabs(chosen())}>{tr('Open in tabs')}</Button>}{pictures(chosen()) && <Button icon="columns" onClick={() => setCompare(chosen().map((r) => r.id))}>{tr('Compare')}</Button>}
          <IconButton icon="copy" label={tr('Copy (Ctrl+C)')} onClick={() => copy(chosen())} /><IconButton icon="folder" label={tr('Move to another folder')} onClick={() => { const all = chosen(); if (all.length && all.every((r) => stored(lib, r))) setStoring(all); else setMoving(all); }} />{lib.sealed && <Button icon="lock" onClick={() => { const all = chosen(); if (all.length) setStoring(all); }}>{tr('To the vault')}</Button>}
          <IconButton icon="trash" label={tr('Delete (Del)')} onClick={() => setDeleting(chosen())} /><Button variant="ghost" onClick={() => setPicked(new Set())}>{tr('Done')}</Button></div>}
      </main>
      {smartMenu && <Menu x={smartMenu.x} y={smartMenu.y} onDone={() => setSmartMenu(null)} items={[
        { icon: 'tag', label: tr('Rename'), run: () => setSaving(smartMenu.s) },
        { icon: 'trash', label: tr('Delete (the files stay)'), run: () => invoke('delete_smart', { id: smartMenu.s.id }).then(() => { if (view.t === 'smart' && view.id === smartMenu.s.id) { setView({ t: 'videos' }); setPast([]); setFocus(-1); setSearch(''); setPicked(new Set()); } reload(); }, say) }]} />}
      {saving && <Dialog title={saving.id == null ? tr('Save this search') : tr('Rename')} onClose={() => setSaving(null)}><form onSubmit={(e) => { e.preventDefault(); if (saving.name.trim()) saveSmart(saving); }}>
        <input className="hz-input" autoFocus value={saving.name} aria-label={tr('Name')} placeholder={tr('Name')} onFocus={(e) => e.target.select()} onChange={(e) => setSaving({ ...saving, name: e.target.value })} />
        <div className="hz-row"><Button variant="primary" type="submit" disabled={!saving.name.trim()}>{tr('Save')}</Button><Button variant="ghost" onClick={() => setSaving(null)}>{tr('Cancel')}</Button></div></form></Dialog>}
      {menu && <Menu x={menu.x} y={menu.y} items={menuItems(menu.e)} onDone={() => setMenu(null)} />}
      {compared.length > 1 && <Compare {...{ lib }} rows={compared} onClose={() => setCompare([])} drop={(r) => setDeleting([r])} fav={favorite} />}
      {moving.length > 0 && <MoveTo {...{ lib, say }} rows={moving} onClose={() => setMoving([])} after={changedFiles} />}
      {storing.length > 0 && <Into {...{ lib, reload, say }} Frame={InDialog} rows={storing} onClose={() => setStoring([])} after={() => setPicked(new Set())} out={() => setOuting(storing)} />}
      {outing.length > 0 && <Out {...{ lib, say }} Frame={InDialog} rows={outing} onClose={() => setOuting([])} after={() => setPicked(new Set())} />}
      {asked && <AskFolder key={asked.what} {...{ asked, lib, reload, say }} Frame={InDialog} onClose={() => setAsked(null)} />}
      {folderMenu && <Menu x={folderMenu.x} y={folderMenu.y} items={ofFolder(folderMenu.f)} onDone={() => setFolderMenu(null)} />}
      {deleting.length > 0 && <Delete {...{ say }} rows={deleting} onClose={() => setDeleting([])} after={changedFiles} />}
      {viewer && <Viewer lib={lib} {...viewer} say={say} edit={setEditing} onClose={(r) => { setViewer(null); setFocus(list.findIndex((e) => e.row?.id === r.id)); }} />}
      {editing && lib && <Editor row={editing} start={goOn?.kind === 'picture' ? goOn.steps : undefined} onClose={() => { setEditing(null); setGoOn(null); }} onSaved={edited} say={say} />}
      {cutting && lib && <Cutter row={cutting} start={goOn?.kind === 'cut' ? goOn.steps : undefined} onClose={() => { setCutting(null); setGoOn(null); }} onSaving={savingCut} say={say} />}
      {joining.length > 1 && <Dialog title={tr('Join videos')} onClose={() => { forget('join', joining.map((r) => r.id)); setJoining([]); setGoOn(null); }}><Join {...{ lib, say }} rows={joining} start={goOn?.kind === 'join' ? goOn.steps : undefined} onClose={() => { setJoining([]); setGoOn(null); }} onSaving={() => { savingCut(); setPicked(new Set()); }} /></Dialog>}
    </div>
    {kept && keptRows.length === kept.files.length && <Dialog title={tr('Go on where you stopped?')} onClose={() => setKept(null)}>
      <p>{kept.kind === 'join' ? tr("The videos you were joining weren't joined. Go on with them?") : tr("Your changes to {name} weren't saved. Go on with them?", { name: label(keptRows[0]) })}</p>
      <div className="hz-row"><Button variant="primary" autoFocus onClick={() => goOnWith(kept)}>{tr('Go on')}</Button><Button variant="ghost" onClick={() => setKept(null)}>{tr('Not now')}</Button><Button variant="danger" onClick={() => { const k = kept; setKept(null); forget(k.kind, k.files).then(askKept); }}>{tr('Discard them')}</Button></div>
    </Dialog>}
    {trouble && <VaultTrouble done={trouble} close={() => setTrouble(null)} />}
    {closing && <Dialog title={tr('Hizou closes in a moment')} onClose={() => {}}><p role="status">{said(closing.what)}</p><p>{sentences(tr('Then it locks and closes.'), closing.may && tr("If you don't want to wait, close it now. What isn't done has to be done again."))}</p>
      <div className="hz-row"><Button variant="primary" autoFocus onClick={() => stay()}>{tr('Go back')}</Button>{closing.may && <Button variant="danger" onClick={() => invoke('close_lock_answer', { now: true })}>{tr('Close now')}</Button>}</div></Dialog>}
    {places && <Menu key={String(!!places.worlds)} x={places.x} y={places.y} items={placeItems(places)} onDone={() => setPlaces(null)} />}
      {asking && <Dialog title={tr('Unlock private folders')} onClose={() => { setAsking(false); setWrong(''); }}>
        <form onSubmit={(e) => { e.preventDefault(); const pin = String(new FormData(e.currentTarget).get('pin')); invoke('unlock', { pin }).then(() => { setAsking(false); setWrong(''); askedKept.current = false; reload(); }, (x) => setWrong(String(x))); }}>
          <input className="hz-input" name="pin" type="password" autoFocus aria-label={tr('PIN')} placeholder={tr('PIN')} />{wrong && <p role="alert" className="hz-wrong">{wrong}</p>}<div className="hz-row"><Button variant="primary" type="submit">{tr('Unlock')}</Button></div></form></Dialog>}
    {toast && <div className={cx('hz-toast', picked.size > 0 && 'hz-toast-up')} role="status">{toast}</div>}
    </>
  );
}
