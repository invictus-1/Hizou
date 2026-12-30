// Hizou on the phone: the gate, the hall, and the pages behind its doors. The library works like on
// the PC (model.ts); this is only how it looks and feels in a hand.
import { Editor } from '../edit/Editor';
import { Cutter } from '../cut/Cutter';
import { Join } from '../cut/Join';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { useCallback, useDeferredValue, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Gate, Lock } from '../Home';
import type { Mode } from '../layout';
import { Bin, type Frame } from '../Bin';
import { entries, inPageOrder, loadLibrary, loadTags, newCovers, NO_FILTER, patch, PHONE, retag, tagsOf, viewKey, type Folder, type Library, type Row, type Sort, type View } from '../model';
import { hearts, slide, still } from '../motion';
import { Details } from '../Panels';
import { Button, cx, Icon, IconButton, useSaved } from '../ui';
import { lookFor, startLook, worldOf } from '../worlds';
import { Which } from '../Subs';
import { Ask } from './Ask';
import { useBack } from './back';
import { forgetScrolls } from './Grid';
import { Hall } from './Hall';
import { Player, type Playing } from './Player';
import { PinSheet, Ready } from './Safe';
import { Settings, Worlds } from './Settings';
import { Setup, type Start, type What } from './Setup';
import { AskFolder, folderActs, Into, Out, stored, type Asked } from '../Store';
import { vaultNews, vaultText, type VaultDone, type VaultJob, type VaultStatus } from '../vaultText';
import { Sheet } from './Sheet';
import { Viewer } from './Viewer';
import { BAR, page, Pin, Tools, Wall, type Page, type Place } from './Wall';
import { said, sentences, tr, trn } from '../words';

const HALL = [page({ t: 'hall' })];
const NONE: ReadonlySet<number> = new Set();
/** The Bin's questions come up from the bottom, like all of the phone's. */
const InSheet: Frame = ({ title, onClose, children }) => <Sheet title={title} onClose={onClose}>{children}</Sheet>;
const TallSheet: Frame = ({ title, onClose, children }) => <Sheet title={title} tall onClose={onClose}>{children}</Sheet>;
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const frame = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));

export default function Phone() {
  const [start, setStart] = useState<Start | null>(null);
  const [lib, setLib] = useState<(Library & { away?: number }) | null>(null);
  const [gate, setGate] = useState<'' | 'shut' | 'open'>('shut'), [slam, setSlam] = useState(false), [cover, setCover] = useState(false);
  /** The password is needed, and nobody has given it yet. */
  const [shut, setShut] = useState(false);
  const [bringing, setBringing] = useState<What | ''>(''), [job, setJob] = useState(''), [vault, setVault] = useState<VaultJob>(null), [trouble, setTrouble] = useState<VaultDone | null>(null);
  const [pages, setPages] = useState<Page[]>(HALL);
  const [theme, saveTheme] = useSaved('theme', 'dark'), [look, setLook] = useState(() => startLook(theme)), [gateLook, setGateLook] = useState('');
  const [sort, setSort] = useSaved<Sort>('sort', { by: 'added', desc: true, seed: 1 }), [mode, setMode] = useSaved<Mode>('mode', 'grid'), [size, setSize] = useSaved('cell', 112);
  const [autoTurn, setAutoTurn] = useSaved('turn', true), [film, setFilm] = useSaved('film', true), [scenes, setScenes] = useSaved('scenes', true);
  /** Every video in sight moves (../Wall.tsx). */
  const [wall, setWall] = useSaved('wall', false);
  /** A folder shows what's in its subfolders too. */
  const [subs, setSubs] = useSaved('subs', true);
  /** Except in these (../Subs.tsx). */
  const [leftOut, setLeftOut] = useSaved<number[]>('leftOut', []), out = useMemo(() => new Set(leftOut), [leftOut]);
  const [patience, setPatience] = useState(1);
  const [sheet, setSheet] = useState<'' | 'sort' | 'subs' | 'worlds' | 'pin'>(''), [detail, setDetail] = useState<number | null>(null);
  /** What's open full screen: everything you can swipe to, and where you are in it. A video in front is played on top. */
  const [viewer, setViewer] = useState<{ ids: number[]; i: number } | null>(null);
  const [picked, setPicked] = useState(NONE), [asking, setAsking] = useState<{ rows: Row[]; pc: number } | null>(null);
  const [editing, setEditing] = useState<number | null>(null), [cutting, setCutting] = useState<Row | null>(null), [joining, setJoining] = useState<Row[]>([]);
  const [playing, setPlaying] = useState<Playing | null>(null), [opening, setOpening] = useState(false), [file, setFile] = useState(0);
  /** Into the vault's own folders, out of them, and what's asked about one (Store.tsx). `readying`: there's no vault yet. */
  const [storing, setStoring] = useState<Row[]>([]), [readying, setReadying] = useState(false), [outing, setOuting] = useState<Row[]>([]), [about, setAbout] = useState<Asked | null>(null), [menu, setMenu] = useState<Folder | null>(null), [pinning, setPinning] = useState(false);
  /** May a fingerprint open the gates? Null until that's known. `byHand`: somebody just closed them here. */
  const [finger, setFinger] = useState<boolean | null>(null), byHand = useRef(false);
  useEffect(() => { if (!shut) return setFinger(null); invoke<{ on: boolean }>('finger').then((f) => setFinger(f.on), () => setFinger(false)); }, [shut]);
  const [toast, setToast] = useState(''), timer = useRef(0);
  /** Counts the times everything was put away: what was asked for before that isn't shown after it. */
  const era = useRef(0);

  const say = useCallback((t: unknown) => { setToast(said(t)); clearTimeout(timer.current); timer.current = window.setTimeout(() => setToast(''), 4000); }, []);
  const load = useCallback(async () => {
    const now = era.current, l = await loadLibrary();
    if (now !== era.current) return;
    setLib(l);
    const t = await loadTags();
    if (now === era.current) setLib((l) => l && { ...l, ...t });
  }, []);

  /* ---------- the gate ---------- */
  useLayoutEffect(() => { document.documentElement.dataset.theme = look; }, [look]);
  const top = pages[pages.length - 1], v = top.v, video = !!playing || opening;
  useEffect(() => {
    if (viewer || video) return; // they choose for themselves
    const dark = v.t === 'hall' || !!gate || getComputedStyle(document.documentElement).colorScheme === 'dark';
    invoke('phone_bars', { light: !dark, hidden: false }).catch(() => {});
  }, [look, v.t, !!viewer, video, !!gate]);

  /** What came of a damaged library when Hizou started. Shown once. */
  const [damage, setDamage] = useState(''), told = useRef(false);
  const begin = async () => { const s = await invoke<Start>('phone_start'); if (s.said && !told.current) { told.current = true; setDamage(s.said); } setStart(s); setPatience(s.patience); setShots(!!s.shots); return s; };
  const openGate = async () => {
    const now = era.current;
    setSlam(false); await frame(); setGate('open');
    await wait(still() ? 50 : 1300);
    if (now === era.current) setGate('');
  };
  /** Is there anything new in the phone's folders? Each time you come back, and when Android says that something changed. */
  const looked = useRef(0), looking = useRef(false);
  const seek = () => { looked.current = Date.now(); looking.current = true; invoke('phone_look').catch(say); };
  const peek = () => { if (Date.now() - looked.current > 3000) seek(); };
  /** After a picture was edited or an earlier version brought back: its new cover is made. */
  const edited = () => { load().catch(say); invoke('phone_look').catch(say); };
  /** Past the password, or there was none. */
  const comeIn = async () => {
    setShut(false);
    const s = await begin();
    if (!s.new) load().then(() => { if (s.own && s.access) peek(); }, say);
    await openGate();
    // One that ended behind shut gates
    invoke<{ last: VaultDone | null; running: VaultJob }>('vault_status').then((v) => { if (v.running) setVault(v.running); if (v.last) ended(v.last); }, () => {});
    if (!s.new && !s.there) say(tr("The folder with your files isn't there. Is the SD card in?"));
  };
  const putAway = () => { era.current++; setLib(null); setPages(HALL); setViewer(null); setPicked(NONE); setAsking(null); leaving.current = false; setEditing(null); setCutting(null); setJoining([]); setPlaying(null); setOpening(false); setDetail(null); setSheet(''); setStoring([]); setReadying(false); setOuting([]); setAbout(null); setMenu(null); setPinning(false); setBringing(''); setJob(''); setVault(null); setTrouble(null); setToast(''); forgetScrolls(); };
  const closeGate = async () => { byHand.current = true; setSlam(true); setGate('open'); await frame(); setGate('shut'); await wait(still() ? 0 : 260); invoke('gate_close').catch(say); };

  /** Something changed while a job was running, maybe by the job itself: that's looked at after it. */
  const later = useRef(false), fresh = useRef(() => {});
  /** When the last look was over, and how long it took. Another app may write files all the time: there's a pause between two looks then, five times as long. */
  const over = useRef(0), took = useRef(0), due = useRef(0);
  fresh.current = () => {
    if (document.hidden || shut || gate || !start?.own || !start.access) return;
    if (vault) { later.current = true; return; }
    const now = Date.now(), pause = looking.current && now - looked.current < 60_000 ? 1000 : over.current + Math.min(30_000, took.current * 5) - now;
    clearTimeout(due.current);
    if (pause > 0) due.current = window.setTimeout(() => fresh.current(), pause); else seek();
  };
  useEffect(() => { (window as any).hizouNew = () => fresh.current(); return () => { delete (window as any).hizouNew; }; }, []);

  /** Screenshots, if somebody allowed them: not while something hidden shows, and not where a password or the recovery key is. */
  const [shots, setShots] = useState(false), clear = shots && !shut && !gate && !!lib && (!lib.hasPin || lib.locked);
  /** One after the other, so that the last thing that was said counts. */
  const line = useRef(Promise.resolve());
  const shade = (clear: boolean) => (line.current = line.current.then(() => invoke<void>('phone_shade', { clear })));
  // A page that was loaded again may begin with the password.
  useEffect(() => { line.current = shade(false).catch(() => {}); }, []);
  useEffect(() => {
    if (!shots) return;
    let shaded: boolean | null = null;
    const tell = () => { const now = clear && !document.querySelector(`input[type=password],.hz-recovery,[aria-label=${JSON.stringify(tr('Recovery key'))}]`); if (now === shaded) return; shaded = now; line.current = shade(now).catch(() => { shaded = null; }); };
    const see = new MutationObserver(tell);
    see.observe(document.body, { childList: true, subtree: true });
    (window as any).hizouShade = () => { shaded = null; tell(); };
    tell();
    return () => { see.disconnect(); delete (window as any).hizouShade; };
  }, [shots, clear]);

  const drawn = useRef(0);
  /** What came of a job with encrypted files. */
  const ended = (d: VaultDone) => { if (d.sum?.failed) setTrouble(d); else { const news = vaultNews(d); if (news) say(news); } if (d.sum?.made) return edited(); if (d.what !== 'tidy') load().catch(say); };
  const guarded = useRef(false);
  guarded.current = !!lib?.hasGate;
  useEffect(() => {
    const off = [
      listen<any[][]>('rows', (e) => setLib((l) => l && patch(l, e.payload))),
      listen<Playing | null>('player', (e) => heard.current(e.payload)),
      // By itself it goes from one video to the next, so where you are goes along.
      listen<Array<{ file: number; on: boolean }>>('player-tabs', (e) => { const on = e.payload.find((t) => t.on); if (!on || leaving.current) return; setFile(on.file); setViewer((v) => { const i = v ? v.ids.indexOf(on.file) : -1; return v && i >= 0 && i !== v.i ? { ...v, i } : v; }); }),
      listen<string>('notice', (e) => say(e.payload)),
      listen<{ what: string; done: number; total: number } | null>('job', (e) => { const j = e.payload; if (!j) { over.current = Date.now(); if (looking.current) { looking.current = false; took.current = over.current - looked.current; } } setJob(!j ? '' : j.total ? tr('{what}, {done} of {total}', { what: said(j.what), done: j.done, total: j.total }) : said(j.what)); }),
      listen<VaultJob>('vault', (e) => setVault(e.payload)),
      listen<VaultDone>('vault-done', (e) => { setVault(null); ended(e.payload); if (later.current) { later.current = false; seek(); } }),
      listen<number[][]>('covers', (e) => { newCovers(e.payload); clearTimeout(drawn.current); drawn.current = window.setTimeout(() => setLib((l) => l && { ...l }), 300); }),
      listen<{ new?: number; changed?: boolean; error?: string }>('looked', (e) => { const l = e.payload; if (l.error) return say(l.error); if (l.new) say(trn('{n} new files in your folders', l.new)); if (l.changed) load().catch(say); }),
      listen<boolean>('locked', (e) => { putAway(); if (e.payload) { setShut(true); setSlam(false); setGate('shut'); } else load().catch(say); }),
    ];
    (async () => {
      const needs = await invoke<boolean>('gate_shut');
      await Promise.race([document.fonts.ready, wait(300)]);
      if (needs) return setShut(true);
      await wait(still() ? 0 : 500);
      await comeIn();
    })().catch(say);
    // Out of sight the gate is in front of everything, so coming back never shows what was open
    // before Hizou knows whether it still may.
    const eyes = async () => {
      if (document.hidden) { if (guarded.current) setCover(true); return; }
      if (!(await invoke<boolean>('gate_shut').catch(() => false))) begin().then((s) => { if (s.own && s.access) peek(); }, () => {});
      setCover(false);
    };
    document.addEventListener('visibilitychange', eyes);
    return () => { off.forEach((p) => p.then((f) => f())); document.removeEventListener('visibilitychange', eyes); };
  }, []);

  const setTheme = (t: string) => { saveTheme(t); setLook(lookFor(t)); };
  const travelling = useRef(false);
  /** To another world: its gate closes in front of you and opens on the new place. */
  const travel = async (t: string) => {
    if (travelling.current) return;
    if (still()) return setTheme(t);
    travelling.current = true;
    const next = lookFor(t);
    saveTheme(t); setGateLook(next); setSlam(true); setGate('open');
    await frame(); setGate('shut'); await wait(260);
    setLook(next); setGateLook('');
    await wait(420); await openGate();
    travelling.current = false;
  };

  /* ---------- getting around ---------- */
  const box = useRef<HTMLDivElement>(null), way = useRef(0);
  const go = (to: Place) => {
    if (viewKey(to as View) === viewKey(v as View)) return;
    const tab = BAR.some(([b]) => b.t === to.t);
    way.current = tab ? 0 : 1;
    // The pages in the bar are all one step from the hall, so back always leads there.
    setPicked(NONE);
    setPages(to.t === 'hall' ? HALL : tab ? [...HALL, page(to)] : [...pages, page(to)]);
  };
  const back = () => { way.current = -1; setPicked(NONE); setPages(pages.length > 1 ? pages.slice(0, -1) : HALL); };
  const change = (c: Partial<Page>) => setPages((all) => [...all.slice(0, -1), { ...all[all.length - 1], ...c }]);
  useBack(pages.length > 1 && back);
  useBack(picked.size > 0 && (() => setPicked(NONE)));
  const here = viewKey(v as View);
  useLayoutEffect(() => { if (way.current) slide(box.current, way.current); way.current = 0; }, [pages.length, here]);

  const view: View = v.t === 'search' ? { t: 'folders' } : (v as View);
  // A leading minus is for leaving a tag out, not for names.
  const typed = useDeferredValue(top.text.startsWith('-') ? '' : top.text);
  const asked = !!typed.trim() || top.filter !== NO_FILTER;
  const browsing = v.t !== 'hall' && v.t !== 'settings' && v.t !== 'bin' && (v.t !== 'search' || asked);
  const list = useMemo(() => (lib && browsing ? entries(lib, view, sort, top.filter, typed, v.t === 'search' || subs, subs ? out : undefined) : []), [lib, here, browsing, sort, top.filter, typed, subs, out]);
  const byId = useMemo(() => new Map(lib?.rows.map((r) => [r.id, r])), [lib]);

  /** The folder in front, if there are others in it. */
  const folder = lib && v.t === 'folder' && lib.folders.get(v.id)?.kids.length ? lib.folders.get(v.id)! : null;

  /* ---------- full screen ---------- */
  const there = (id: number) => { const r = byId.get(id); return r && !r.missing ? r : undefined; };
  const rows = useMemo(() => (viewer ? viewer.ids.flatMap((id) => there(id) ?? []) : []), [viewer?.ids, byId]);
  // Files can be gone since: the one that was in front, or else the one that took its place.
  const at = useMemo(() => { if (!viewer) return 0; const i = rows.findIndex((r) => r.id === viewer.ids[viewer.i]); return i >= 0 ? i : Math.max(0, Math.min(rows.length - 1, viewer.ids.slice(0, viewer.i).filter(there).length)); }, [viewer, rows]);
  useEffect(() => { if (viewer && lib && !rows.length) setViewer(null); }, [rows.length]);
  /** The player is closing, because a picture comes after the video. Nothing new is played until it has. */
  const leaving = useRef(false), tapped = useRef(false), want = useRef<Row>(undefined);
  const start_ = (ids: number[], r: Row, at?: number) => {
    const queue = ids.filter((id) => byId.get(id)?.video);
    setOpening(true); setFile(r.id);
    invoke('play', { queue, at: queue.indexOf(r.id), from: at ?? null }).catch((e) => { setOpening(false); say(e); });
  };
  const openRow = (r: Row, at?: number) => {
    if (!lib) return;
    if (r.missing) return say(tr("That file isn't there any more."));
    const around = list.flatMap((e) => (e.row ? [e.row] : [])), all = around.some((x) => x.id === r.id) ? around : [r];
    // A folder of only pictures is read like a book, whatever the wall's order is.
    const rows = v.t === 'folder' && all.every((x) => !x.video) ? inPageOrder(lib, all) : all, ids = rows.map((x) => x.id);
    setViewer({ ids, i: ids.indexOf(r.id) });
    tapped.current = true; want.current = undefined;
    if (r.video) start_(ids, r, at);
  };
  /** On to another one, by swiping or with the strip. */
  const turnTo = (i: number) => {
    const r = rows[i];
    if (!viewer || !r) return;
    setViewer({ ids: rows.map((x) => x.id), i });
    tapped.current = false; want.current = r;
    if (leaving.current) return; // it's played once the player has closed
    if (r.video) start_(rows.map((x) => x.id), r);
    else if (playing) { leaving.current = true; invoke('player_do', { what: 'close', value: null }).catch(() => { leaving.current = false; }); }
  };
  const heard = useRef((_: Playing | null) => {});
  heard.current = (p) => {
    if (p) {
      setOpening(false);
      // Closed in the moment before it began.
      if (!viewer && !opening && !playing) { invoke('player_do', { what: 'close', value: null }).catch(() => {}); return; }
      return setPlaying(p);
    }
    setPlaying(null); setOpening(false);
    if (!leaving.current) return viewer ? closeViewer(rows[at]) : undefined;
    leaving.current = false;
    const r = want.current;
    if (r?.video) start_(rows.map((x) => x.id), r);
  };
  const closeViewer = (r?: Row) => { setViewer(null); setDetail(null); if (r) change({ seen: list.findIndex((e) => e.row?.id === r.id) }); };
  const lately = useRef<number[]>([]);
  const surprise = () => {
    const all = lib?.rows.filter((r) => r.main) ?? [], videos = all.filter((r) => r.video), some = videos.length ? videos : all, fresh = some.filter((r) => !lately.current.includes(r.id));
    const pool = fresh.length ? fresh : some, r = pool[Math.floor(Math.random() * pool.length)];
    if (!r) return say(tr('There is nothing to open yet.'));
    lately.current = [...lately.current.slice(-50), r.id];
    openRow(r);
  };
  const favorite = (r: Row) => { if (!r.fav) hearts(); invoke('set_favorite', { item: r.item, on: !r.fav }).catch(say); };
  const tagItems = async (items: number[], name: string, on: boolean) => {
    try {
      const id = await invoke<number>('tag_items', { items, name, on });
      if (lib?.tagById.get(id)?.blocked === false) setLib((l) => l && retag(l, items, id, on)); else { const t = await loadTags(); setLib((l) => l && { ...l, ...t }); }
    } catch (e) { say(e); }
  };

  const world = worldOf(look), shown = detail == null ? undefined : byId.get(detail);
  const setup = !shut && start && (start.new || bringing);
  /** From the details to somewhere else: they and the picture behind them make room. */
  const leaveFor = (to: () => void) => { setDetail(null); setViewer(null); if (playing) invoke('player_do', { what: 'close', value: null }).catch(() => {}); to(); };
  const mine = (r: Row) => !start?.from || r.id >= PHONE;
  /** Asks first. What came from the PC stays. */
  const del = (all: Row[]) => { const rows = all.filter(mine), pc = all.length - rows.length; if (!rows.length) return say(tr('The folder from your PC is only read here. Delete it in Hizou on the PC, then open a newer copy.')); setAsking({ rows, pc }); };
  /** Into the vault. The first time, that needs a password and a place for it. */
  const store = async (all: Row[]) => {
    const rows = all.filter(mine);
    if (!rows.length) return say(tr('The folder from your PC is only read here.'));
    if (vault) return say(tr("Hizou is still busy with your files. Try again when it's done."));
    try { const s = await invoke<VaultStatus>('vault_status'); setReadying(!s.on || !s.dirs.some((d) => d.now)); setStoring(rows); } catch (e) { say(e); }
  };
  /** Takes the engine over from what's playing, so the player goes without being closed. */
  const cut = (r: Row) => { setDetail(null); setPicked(NONE); setPlaying(null); setOpening(false); setViewer(null); setCutting(r); };
  const savingCut = () => say(tr('Saving the new video. You can go on meanwhile.'));
  const chosen = () => [...picked].flatMap((id) => byId.get(id) ?? []);
  const pick = (id: number) => setPicked((p) => { const n = new Set(p); if (!n.delete(id)) n.add(id); return n; });
  return (
    <div className={cx('ph', (video || cutting) && 'watching')}>
      <div className="ph-back">
        {setup ? <Setup start={start} want={bringing || undefined} again={() => begin().catch(say)} cancel={start.new ? undefined : () => setBringing('')} done={(what) => { looked.current = 0; putAway(); begin().then(async (s) => { await load(); if (what !== 'own' && s.own) peek(); }).catch(say); }} />
          : !shut && readying && start ? <Ready {...{ start, say }} has={!!lib?.hasGate} cancel={() => { setReadying(false); setStoring([]); }} done={() => { load().then(() => setReadying(false), say); }} open={() => { setReadying(false); setStoring([]); setPicked(NONE); setBringing('left'); }} />
          : !shut && <div ref={box} key={v.t === 'hall' ? 'hall' : 'page'} className="ph-room">
            {v.t === 'hall' ? <Hall {...{ lib, world, surprise }} job={vault ? vaultText(vault) : job} lit={gate !== 'shut'} go={(d) => go(d.t === 'tags' ? { t: 'search' } : d)} worlds={() => setSheet('worlds')} settings={() => go({ t: 'settings' })} unlock={() => setSheet('pin')} shut={closeGate} />
              : v.t === 'bin' ? <div className="ph-page"><Bin phone has={start?.bin} Frame={InSheet} say={say} locked={lib?.locked} changed={() => { load().catch(say); invoke('phone_look').catch(say); }}
                title={(n, clear) => <header className="ph-bar">{n ? <IconButton icon="close" label={tr('Stop selecting')} onClick={clear} /> : <IconButton icon="back" label={tr('Back')} onClick={back} />}<b>{n ? trn('{n} selected', n) : tr('Bin')}</b></header>} /></div>
              : v.t === 'settings' && start ? <Settings unlock={() => setSheet('pin')} {...{ lib, job, vault, patience, setPatience, shots, setShots, theme, setTheme, autoTurn, setAutoTurn, film, setFilm, back, say }} openBin={() => go({ t: 'bin' })} start={start!} away={lib?.away ?? 0} from={start?.from ?? null} shut={closeGate} reload={() => load().catch(say)} bring={setBringing} />
              : lib ? <Wall more={v.t === 'folder' && lib.folders.get(v.id)?.safe === 1 ? () => setMenu(lib.folders.get(v.id)!) : null} {...{ lib, top, change, back, go, list, sort, mode, size, asked, picked, setPicked, wall }} calm={!video && !viewer && !shown && !sheet && !editing && !cutting && !joining.length} deep={!BAR.some(([b]) => b.t === v.t)} tools={() => setSheet('sort')}
                open={(i) => { const e = list[i]; if (picked.size) { if (e?.row) pick(e.row.id); } else if (e?.folder) go({ t: 'folder', id: e.folder.id }); else if (e) openRow(e.row); }} hold={(i) => { const r = list[i]?.row; if (r) pick(r.id); }} />
              : <div className="hz-none"><p role="status">{tr('Opening your library…')}</p></div>}</div>}
        {!setup && !shut && !readying && picked.size > 0 ? <div className="ph-nav ph-picked" role="toolbar" aria-label={tr("With what's selected")}>
          <button type="button" onClick={() => { const all = chosen(), on = !all.every((r) => r.fav); if (on) hearts(); Promise.all([...new Set(all.map((r) => r.item))].map((item) => invoke('set_favorite', { item, on }))).then(() => setPicked(NONE), say); }}><Icon name="heart" /><span>{tr('Favorite')}</span></button>
          <button type="button" disabled={picked.size > 1} onClick={() => setDetail([...picked][0])}><Icon name="info" /><span>{tr('Details')}</span></button>
          {picked.size > 1 && chosen().every((r) => r.video && mine(r)) && <button type="button" onClick={() => setJoining(chosen())}><Icon name="join" /><span>{tr('Join')}</span></button>}
          <button type="button" onClick={() => store(chosen())}><Icon name="lock" /><span>{lib && chosen().every((r) => stored(lib, r)) ? tr('Move') : tr('To vault')}</span></button>
          <button type="button" onClick={() => del(chosen())}><Icon name="trash" /><span>{tr('Delete')}</span></button></div>
          : !setup && !shut && !readying && v.t !== 'hall' && v.t !== 'settings' && v.t !== 'bin' && <nav className="ph-nav" aria-label={tr('Pages')}>{BAR.map(([to, icon, name]) => <button key={to.t} type="button" aria-current={pages[1]?.v.t === to.t ? 'page' : undefined} onClick={() => go(to)}><Icon name={icon} /><span>{name}</span></button>)}</nav>}
      </div>
      {viewer && !playing && lib && rows.length > 0 && <Viewer enter={!want.current} {...{ lib, rows, film, favorite, say }} i={at} setI={turnTo} details={(r) => setDetail(r.id)} edit={(r) => setEditing(r.id)} del={mine(rows[at]) ? (r) => del([r]) : null} play={(r) => { tapped.current = true; start_(rows.map((x) => x.id), r); }} onClose={closeViewer} />}
      {editing != null && lib && byId.get(editing) && <Editor phone row={byId.get(editing)!} onClose={() => setEditing(null)} onSaved={edited} say={say} />}
      {cutting && <Cutter phone row={cutting} onClose={() => setCutting(null)} onSaving={savingCut} say={say} />}
      {joining.length > 1 && lib && <Sheet title={tr('Join videos')} tall onClose={() => setJoining([])}>{(close) => <Join phone {...{ lib, say }} rows={joining} onClose={close} onSaving={() => { savingCut(); setPicked(NONE); }} />}</Sheet>}
      {opening && !playing && <div className={cx('ph-opening', viewer && 'over')}><div className="ph-spin" role="status" aria-label={tr('Loading')} /></div>}
      {playing && lib && <Player {...{ lib, rows, film, scenes, setScenes, favorite }} info={playing} row={byId.get(file)} i={at} go={turnTo} turns={autoTurn && tapped.current} hush={!!shown || !!asking} details={(r) => setDetail(r.id)} del={byId.get(file) && mine(byId.get(file)!) ? (r) => del([r]) : null} />}
      {asking && <Ask {...asking} bin={!!start?.bin} say={say} onClose={() => setAsking(null)} after={() => {
        setPicked(NONE); setDetail(null);
        // A video that's playing is closed first, and with it what's open.
        if (playing) invoke('player_do', { what: 'close', value: null }).catch(() => {});
        load().catch(say); }} />}
      {shown && lib && <Sheet title={tr('Details')} tall onClose={() => setDetail(null)}>{(close) => <Details phone lib={lib} row={shown} onClose={close} tagItems={tagItems} favorite={favorite} say={say} edit={(r) => { close(); setPicked(NONE); setEditing(r.id); }} cut={mine(shown) ? cut : undefined} edited={edited} rename={(r) => { close(); setAbout({ what: 'file', row: r }); }}
        play={(at) => { if (viewer && !shown.video) return close(); if (playing && file === shown.id) { if (at != null) invoke('player_do', { what: 'seek', value: String(at) }).catch(say); invoke('player_do', { what: 'pause', value: 'no' }).catch(say); return close(); } setPicked(NONE); leaveFor(() => openRow(shown, at)); }}
        like={(r) => { if (tagsOf(lib, r.item).length) leaveFor(() => go({ t: 'like', id: r.item })); else say(tr('More like this goes by tags, and this one has none.')); }}
        go={(id) => leaveFor(() => go({ t: 'tag', id }))} />}</Sheet>}
      {storing.length > 0 && !readying && lib && <Into phone bin={!!start?.bin} {...{ lib, say }} Frame={TallSheet} reload={load} rows={storing} onClose={() => setStoring([])} after={() => setPicked(NONE)} out={() => setOuting(storing)} />}
      {outing.length > 0 && lib && <Out phone {...{ lib, say }} Frame={TallSheet} rows={outing} onClose={() => setOuting([])} after={() => setPicked(NONE)} />}
      {about && lib && <AskFolder key={about.what} {...{ lib, say }} asked={about} Frame={InSheet} reload={load} onClose={() => setAbout(null)} />}
      {menu && lib && <Sheet title={menu.name} onClose={() => setMenu(null)}>{(close) => <><div className="ph-shelf">{folderActs(lib, lib.folders.get(menu.id) ?? menu, setAbout, load, say, back, () => setPinning(true)).map((a) => a !== '-' && <button key={a.label} type="button" onClick={() => { close(); a.run(); }}><Icon name={a.icon} /><span>{a.label}</span></button>)}</div>
        {menu.parent == null && <p className="ph-small">{tr("What's in here is only in Hizou, encrypted, and no other app can open it. The encrypted files are in the folder “Hizou Phone Vault”, which stays if Hizou is ever uninstalled. With your password, Hizou opens them again, in the same folders.")}</p>}</>}</Sheet>}
      {pinning && <PinSheet has={false} say={say} done={() => load().catch(say)} onClose={() => setPinning(false)} />}
      {sheet === 'worlds' && <Sheet title={tr('Change world')} onClose={() => setSheet('')}>{(close) => <Worlds theme={theme} setTheme={(t) => { close(); setTimeout(() => travel(t), still() ? 0 : 240); }} />}</Sheet>}
      {sheet === 'pin' && <Sheet title={tr('Private folders')} onClose={() => setSheet('')}>{(close) => <Pin done={() => { close(); load().catch(say); }} />}</Sheet>}
      {sheet === 'sort' && lib && <Sheet title={tr('Sort and filter')} onClose={() => setSheet('')}>{(close) => <Tools {...{ lib, sort, setSort, mode, setMode, size, setSize, wall, setWall, subs, setSubs, folder, out }} filter={top.filter} setFilter={(filter) => change({ filter })} count={list.length}
        choose={() => { close(); setTimeout(() => setSheet('subs'), still() ? 0 : 240); }} />}</Sheet>}
      {sheet === 'subs' && lib && folder && <Sheet title={tr('Subfolders that show here')} onClose={() => setSheet('')}><div className="ph-subs"><Which {...{ lib, folder, out }} title={false} setOut={(o) => setLeftOut([...o])} /></div></Sheet>}
      {trouble && <Sheet title={trn("{n} files couldn't be done", trouble.sum!.failed)} tall onClose={() => setTrouble(null)}>{(close) => <div className="ph-ask"><p>{sentences(vaultNews(trouble), tr("Here's why:"))}</p>
        {trouble.sum!.why.map((w) => <p key={w} className="hz-path">{w}</p>)}{trouble.sum!.failed > trouble.sum!.why.length && <p>{tr('and {n} more', { n: trouble.sum!.failed - trouble.sum!.why.length })}</p>}<Button variant="primary" onClick={close}>{tr('OK')}</Button></div>}</Sheet>}
      {damage && <Sheet title={tr('Your library was damaged')} onClose={() => setDamage('')}>{(close) => <div className="ph-ask"><p>{said(damage)}</p><Button variant="primary" onClick={close}>{tr('OK')}</Button></div>}</Sheet>}
      {toast && <div className="hz-toast ph-toast" role="status">{toast}</div>}
      {gate && <Gate open={gate === 'open'} slam={slam} look={gateLook || look} />}
      {gate === 'shut' && shut && finger != null && <Lock look={look} finger={finger ? { now: !byHand.current } : undefined} enter={() => { byHand.current = false; comeIn().catch(say); }} />}
      {cover && !gate && <div className="ph-cover"><Gate open={false} slam={false} look={look} /></div>}
    </div>
  );
}
