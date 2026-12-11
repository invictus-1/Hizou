// Hizou on the phone: the gate, the hall, and the pages behind its doors. The library works like on
// the PC (model.ts); this is only how it looks and feels in a hand.
import { Editor } from '../edit/Editor';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { useCallback, useDeferredValue, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Gate, Lock } from '../Home';
import type { Mode } from '../layout';
import { entries, inPageOrder, loadLibrary, loadTags, many, newCovers, NO_FILTER, patch, retag, tagsOf, viewKey, type Library, type Row, type Sort, type View } from '../model';
import { hearts, slide, still } from '../motion';
import { Details } from '../Panels';
import { Button, cx, Icon, useSaved } from '../ui';
import { lookFor, startLook, worldOf } from '../worlds';
import { useBack } from './back';
import { forgetScrolls } from './Grid';
import { Hall } from './Hall';
import { Player, type Playing } from './Player';
import { Settings, Worlds } from './Settings';
import { Setup, type Start, type What } from './Setup';
import { vaultNews, vaultText, type VaultDone, type VaultJob } from '../vaultText';
import { Sheet } from './Sheet';
import { Viewer } from './Viewer';
import { BAR, page, Pin, Tools, Wall, type Page, type Place } from './Wall';

const HALL = [page({ t: 'hall' })];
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
  const [autoTurn, setAutoTurn] = useSaved('turn', true);
  const [patience, setPatience] = useState(1);
  const [sheet, setSheet] = useState<'' | 'sort' | 'worlds' | 'pin'>(''), [detail, setDetail] = useState<number | null>(null);
  const [viewer, setViewer] = useState<{ ids: number[]; start: number } | null>(null);
  const [editing, setEditing] = useState<number | null>(null);
  const [playing, setPlaying] = useState<Playing | null>(null), [opening, setOpening] = useState(false), [file, setFile] = useState(0);
  const [toast, setToast] = useState(''), timer = useRef(0);
  /** Counts the times everything was put away: what was asked for before that isn't shown after it. */
  const era = useRef(0);

  const say = useCallback((t: unknown) => { setToast(String(t)); clearTimeout(timer.current); timer.current = window.setTimeout(() => setToast(''), 4000); }, []);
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

  const begin = async () => { const s = await invoke<Start>('phone_start'); setStart(s); setPatience(s.patience); return s; };
  const openGate = async () => {
    const now = era.current;
    setSlam(false); await frame(); setGate('open');
    await wait(still() ? 50 : 1300);
    if (now === era.current) setGate('');
  };
  /** Is there anything new in the phone's folders? Not more than once a minute. */
  const looked = useRef(0);
  const peek = () => { if (Date.now() - looked.current < 60_000) return; looked.current = Date.now(); invoke('phone_look').catch(say); };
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
    if (!s.new && !s.there) say("The folder with your files isn't there. Is the SD card in?");
  };
  const putAway = () => { era.current++; setLib(null); setPages(HALL); setViewer(null); setEditing(null); setPlaying(null); setOpening(false); setDetail(null); setSheet(''); setBringing(''); setJob(''); setVault(null); setTrouble(null); setToast(''); forgetScrolls(); };
  const closeGate = async () => { setSlam(true); setGate('open'); await frame(); setGate('shut'); await wait(still() ? 0 : 260); invoke('gate_close').catch(say); };

  const drawn = useRef(0);
  /** What came of a job with encrypted files. */
  const ended = (d: VaultDone) => { if (d.sum?.failed) setTrouble(d); else { const said = vaultNews(d); if (said) say(said); } if (d.what !== 'tidy') load().catch(say); };
  const guarded = useRef(false);
  guarded.current = !!lib?.hasGate;
  useEffect(() => {
    const off = [
      listen<any[][]>('rows', (e) => setLib((l) => l && patch(l, e.payload))),
      listen<Playing | null>('player', (e) => { setOpening(false); setPlaying(e.payload); }),
      listen<Array<{ file: number; on: boolean }>>('player-tabs', (e) => { const on = e.payload.find((t) => t.on); if (on) setFile(on.file); }),
      listen<string>('notice', (e) => say(e.payload)),
      listen<{ what: string; done: number; total: number } | null>('job', (e) => { const j = e.payload; setJob(!j ? '' : j.total ? `${j.what}, ${j.done.toLocaleString()} of ${j.total.toLocaleString()}` : j.what); }),
      listen<VaultJob>('vault', (e) => setVault(e.payload)),
      listen<VaultDone>('vault-done', (e) => { setVault(null); ended(e.payload); }),
      listen<number[][]>('covers', (e) => { newCovers(e.payload); clearTimeout(drawn.current); drawn.current = window.setTimeout(() => setLib((l) => l && { ...l }), 300); }),
      listen<{ new?: number; changed?: boolean; error?: string }>('looked', (e) => { const l = e.payload; if (l.error) return say(l.error); if (l.new) say(`${many(l.new, 'new file')} in your folders`); if (l.changed) load().catch(say); }),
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
    setPages(to.t === 'hall' ? HALL : tab ? [...HALL, page(to)] : [...pages, page(to)]);
  };
  const back = () => { way.current = -1; setPages(pages.length > 1 ? pages.slice(0, -1) : HALL); };
  const change = (c: Partial<Page>) => setPages((all) => [...all.slice(0, -1), { ...all[all.length - 1], ...c }]);
  useBack(pages.length > 1 && back);
  const here = viewKey(v as View);
  useLayoutEffect(() => { if (way.current) slide(box.current, way.current); way.current = 0; }, [pages.length, here]);

  const view: View = v.t === 'search' ? { t: 'folders' } : (v as View);
  // A leading minus is for leaving a tag out, not for names.
  const typed = useDeferredValue(top.text.startsWith('-') ? '' : top.text);
  const asked = !!typed.trim() || top.filter !== NO_FILTER;
  const browsing = v.t !== 'hall' && v.t !== 'settings' && (v.t !== 'search' || asked);
  const list = useMemo(() => (lib && browsing ? entries(lib, view, sort, top.filter, typed, v.t === 'search') : []), [lib, here, browsing, sort, top.filter, typed]);
  const byId = useMemo(() => new Map(lib?.rows.map((r) => [r.id, r])), [lib]);

  const openRow = (r: Row, at?: number) => {
    if (!lib) return;
    const alike = list.flatMap((e) => (e.row && e.row.video === r.video ? [e.row] : [])), queue = alike.some((x) => x.id === r.id) ? alike : [r];
    if (r.video) {
      setOpening(true); setFile(r.id);
      invoke('play', { queue: queue.map((x) => x.id), at: queue.findIndex((x) => x.id === r.id), from: at ?? null }).catch((e) => { setOpening(false); say(e); });
    } else {
      const rows = v.t === 'folder' ? inPageOrder(lib, queue) : queue;
      setViewer({ ids: rows.map((x) => x.id), start: rows.findIndex((x) => x.id === r.id) });
    }
  };
  const lately = useRef<number[]>([]);
  const surprise = () => {
    const all = lib?.rows.filter((r) => r.main) ?? [], videos = all.filter((r) => r.video), some = videos.length ? videos : all, fresh = some.filter((r) => !lately.current.includes(r.id));
    const pool = fresh.length ? fresh : some, r = pool[Math.floor(Math.random() * pool.length)];
    if (!r) return say('There is nothing to open yet.');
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
  const rows = useMemo(() => (viewer ? viewer.ids.flatMap((id) => byId.get(id) ?? []) : []), [viewer, byId]);
  const setup = !shut && start && (start.new || bringing);
  /** From the details to somewhere else: they and the picture behind them make room. */
  const leaveFor = (to: () => void) => { setDetail(null); setViewer(null); to(); };
  return (
    <div className={cx('ph', video && 'watching')}>
      <div className="ph-back">
        {setup ? <Setup start={start} want={bringing || undefined} again={() => begin().catch(say)} cancel={start.new ? undefined : () => setBringing('')} done={(what) => { looked.current = 0; putAway(); begin().then(async (s) => { await load(); if (what !== 'own' && s.own) peek(); }).catch(say); }} />
          : !shut && <div ref={box} key={v.t === 'hall' ? 'hall' : 'page'} className="ph-room">
            {v.t === 'hall' ? <Hall {...{ lib, world, surprise }} job={vault ? vaultText(vault) : job} lit={gate !== 'shut'} go={(d) => go(d.t === 'tags' ? { t: 'search' } : d)} worlds={() => setSheet('worlds')} settings={() => go({ t: 'settings' })} unlock={() => setSheet('pin')} shut={closeGate} />
              : v.t === 'settings' && start ? <Settings {...{ lib, job, vault, patience, setPatience, theme, setTheme, autoTurn, setAutoTurn, back, say }} start={start!} away={lib?.away ?? 0} from={start?.from ?? null} shut={closeGate} reload={() => load().catch(say)} bring={setBringing} />
              : lib ? <Wall {...{ lib, top, change, back, go, list, sort, mode, size, asked }} deep={!BAR.some(([b]) => b.t === v.t)} tools={() => setSheet('sort')}
                open={(i) => { const e = list[i]; if (e?.folder) go({ t: 'folder', id: e.folder.id }); else if (e) openRow(e.row); }} hold={(i) => { const r = list[i]?.row; if (r) setDetail(r.id); }} />
              : <div className="hz-none"><p role="status">Opening your library…</p></div>}</div>}
        {!setup && !shut && v.t !== 'hall' && v.t !== 'settings' && <nav className="ph-nav" aria-label="Pages">{BAR.map(([to, icon, name]) => <button key={to.t} type="button" aria-current={pages[1]?.v.t === to.t ? 'page' : undefined} onClick={() => go(to)}><Icon name={icon} /><span>{name}</span></button>)}</nav>}
      </div>
      {viewer && lib && rows.length > 0 && <Viewer lib={lib} rows={rows} start={Math.min(viewer.start, rows.length - 1)} favorite={favorite} say={say} details={(r) => setDetail(r.id)} edit={(r) => setEditing(r.id)} onClose={(r) => { setViewer(null); change({ seen: list.findIndex((e) => e.row?.id === r.id) }); }} />}
      {editing != null && lib && byId.get(editing) && <Editor phone row={byId.get(editing)!} onClose={() => setEditing(null)} onSaved={edited} say={say} />}
      {opening && !playing && <div className="ph-opening"><div className="ph-spin" role="status" aria-label="Loading" /></div>}
      {playing && lib && <Player info={playing} row={byId.get(file)} {...{ favorite, autoTurn }} />}
      {shown && lib && <Sheet title="Details" tall onClose={() => setDetail(null)}>{(close) => <Details phone lib={lib} row={shown} onClose={close} tagItems={tagItems} favorite={favorite} say={say} edit={(r) => { close(); setEditing(r.id); }} edited={edited}
        play={(at) => { if (viewer && !shown.video) return close(); leaveFor(() => openRow(shown, at)); }}
        like={(r) => { if (tagsOf(lib, r.item).length) leaveFor(() => go({ t: 'like', id: r.item })); else say('More like this goes by tags, and this one has none.'); }}
        go={(id) => leaveFor(() => go({ t: 'tag', id }))} />}</Sheet>}
      {sheet === 'worlds' && <Sheet title="Change world" onClose={() => setSheet('')}>{(close) => <Worlds theme={theme} setTheme={(t) => { close(); setTimeout(() => travel(t), still() ? 0 : 240); }} />}</Sheet>}
      {sheet === 'pin' && <Sheet title="Private folders" onClose={() => setSheet('')}>{(close) => <Pin done={() => { close(); load().catch(say); }} />}</Sheet>}
      {sheet === 'sort' && lib && <Sheet title="Sort and filter" onClose={() => setSheet('')}><Tools {...{ lib, sort, setSort, mode, setMode, size, setSize }} filter={top.filter} setFilter={(filter) => change({ filter })} count={list.length} /></Sheet>}
      {trouble && <Sheet title={`${many(trouble.sum!.failed, 'file')} couldn't be done`} tall onClose={() => setTrouble(null)}>{(close) => <div className="ph-ask"><p>{vaultNews(trouble)} Here's why:</p>
        {trouble.sum!.why.map((w) => <p key={w} className="hz-path">{w}</p>)}{trouble.sum!.failed > trouble.sum!.why.length && <p>and {trouble.sum!.failed - trouble.sum!.why.length} more</p>}<Button variant="primary" onClick={close}>OK</Button></div>}</Sheet>}
      {toast && <div className="hz-toast ph-toast" role="status">{toast}</div>}
      {gate && <Gate open={gate === 'open'} slam={slam} look={gateLook || look} />}
      {gate === 'shut' && shut && <Lock look={look} enter={() => comeIn().catch(say)} />}
      {cover && !gate && <div className="ph-cover"><Gate open={false} slam={false} look={look} /></div>}
    </div>
  );
}
