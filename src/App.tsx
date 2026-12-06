import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { open as pickFolder } from '@tauri-apps/plugin-dialog';
import React, { useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from 'react';
import { Browse, type Acts } from './Browse';
import { entries, inPageOrder, loadLibrary, many, NO_FILTER, patch, SORTS, viewKey, type Filter, type Folder, type Library, type Row, type Sort, type SortKey, type View } from './model';
import { Details, Settings, Stats, Viewer, Welcome, type Update } from './Panels';
import { Button, cx, Dialog, Icon, IconButton, Menu, Pick, useSaved, type IconName, type MenuItem } from './ui';

type Job = { what: string; done: number; total: number } | null;
const NAV: Array<[View['t'], IconName, string]> = [['videos', 'film', 'Videos'], ['images', 'image', 'Images'], ['continue', 'resume', 'Continue watching'], ['recent', 'history', 'Recently played'], ['favorites', 'heart', 'Favorites']];

function Tree({ f, depth, view, go, openIds, toggle }: { f: Folder; depth: number; view: View; go: (v: View) => void; openIds: Set<number>; toggle: (id: number) => void }) {
  const on = view.t === 'folder' && view.id === f.id, isOpen = openIds.has(f.id);
  return (
    <>
      <div className={cx('hz-nav hz-tree', on && 'on')} style={{ paddingLeft: 4 + depth * 14 }}>
        <button type="button" className={cx('hz-twist', isOpen && 'open')} style={{ visibility: f.kids.length ? 'visible' : 'hidden' }} aria-label={isOpen ? `Close ${f.name}` : `Open ${f.name}`} onClick={() => toggle(f.id)}><Icon name="next" size={14} /></button>
        <button type="button" className="hz-nav-main" title={f.path} onClick={() => go({ t: 'folder', id: f.id })}><span>{f.name}</span><em>{(f.videos + f.images).toLocaleString()}</em></button>
      </div>
      {isOpen && f.kids.map((k) => <Tree key={k.id} {...{ view, go, openIds, toggle }} f={k} depth={depth + 1} />)}
    </>
  );
}

export default function App() {
  const [lib, setLib] = useState<Library | null>(null);
  const [empty, setEmpty] = useState(false);
  const [job, setJob] = useState<Job>(null);
  const [toast, setToast] = useState('');
  const [update, setUpdate] = useState<Update | null>(null);
  const [past, setPast] = useState<View[]>([]);
  const [view, setView] = useSaved<View>('view', { t: 'videos' });
  const [sort, setSort] = useSaved<Sort>('sort', { by: 'added', desc: true, seed: 1 });
  const [size, setSize] = useSaved('size', 260);
  const [mode, setMode] = useSaved<'grid' | 'list'>('mode', 'grid');
  const [deep, setDeep] = useSaved('deep', false);
  const [theme, setTheme] = useSaved('theme', 'dark');
  const [tree, setTree] = useSaved<number[]>('tree', []);
  const [filter, setFilter] = useState<Filter>(NO_FILTER);
  const [filters, setFilters] = useState(false);
  const [search, setSearch] = useState('');
  const [focus, setFocus] = useState(-1);
  const [detail, setDetail] = useState<number | null>(null);
  const [menu, setMenu] = useState<{ i: number; x: number; y: number } | null>(null);
  const [viewer, setViewer] = useState<{ rows: Row[]; start: number } | null>(null);
  const [asking, setAsking] = useState(false);
  const [wrong, setWrong] = useState('');
  const find = useRef<HTMLInputElement>(null);
  const timer = useRef(0);

  const say = useCallback((t: unknown) => { setToast(String(t)); clearTimeout(timer.current); timer.current = window.setTimeout(() => setToast(''), 5000); }, []);
  const reload = useCallback(() => loadLibrary().then(setLib, say), []);
  useEffect(() => { document.documentElement.dataset.theme = theme; }, [theme]);

  /** Checks the folders, then fills in covers and previews. */
  const scan = useCallback(async (loud: boolean) => {
    try {
      const s = await invoke<{ added: number; moved: number; missing: number; back: number; offline: string[] }>('scan');
      const news = [s.added && `${many(s.added, 'new file')}`, s.moved && `${s.moved} moved`, s.back && `${s.back} back`, s.missing && `${s.missing} missing`, s.offline.length && `${many(s.offline.length, 'folder')} not connected`].filter(Boolean).join(', ');
      if (news || loud) say(news ? `Library checked: ${news}.` : 'Library checked. Nothing has changed.');
      await reload();
      if (await invoke<number>('make_media')) await reload();
    } catch (e) { say(e); }
  }, []);

  useEffect(() => {
    const off = [
      listen<Job>('job', (e) => setJob(e.payload)),
      listen<any[][]>('rows', (e) => setLib((l) => l && patch(l, e.payload))),
      listen<Update>('update', (e) => setUpdate(e.payload)),
      listen<string>('notice', (e) => say(e.payload)),
      listen('locked', () => { setViewer(null); setDetail(null); setMenu(null); setSearch(''); setPast([]); setView({ t: 'videos' }); reload(); }),
    ];
    invoke<Update>('update_status').then(setUpdate, say);
    (async () => {
      const none = await invoke<boolean>('is_empty');
      setEmpty(none);
      if (!none) await reload();
      await new Promise(requestAnimationFrame);
      await invoke('show_main');
      invoke('warm_player').catch(say);
      if (!none) scan(false);
    })().catch(say);
    return () => off.forEach((p) => p.then((f) => f()));
  }, []);

  const go = (v: View) => {
    if (viewKey(v) === viewKey(view)) return;
    setPast([...past.slice(-50), view]);
    setView(v); setFocus(-1); setSearch('');
  };
  const back = () => {
    if (!past.length) return;
    setView(past[past.length - 1]); setPast(past.slice(0, -1)); setFocus(-1); setSearch('');
  };
  const pickSort = (by: SortKey) => setSort({ by, desc: sort.by === by ? !sort.desc : by !== 'name', seed: Date.now() % 1e9 });

  const typed = useDeferredValue(search);
  const list = useMemo(() => (lib && view.t !== 'stats' && view.t !== 'settings' ? entries(lib, view, sort, filter, typed, deep) : []), [lib, view, sort, filter, typed, deep]);
  const byId = useMemo(() => new Map(lib?.rows.map((r) => [r.id, r])), [lib]);

  const openRow = (r: Row, from?: number) => {
    if (!lib) return;
    if (r.missing) return say('This file isn\'t on disk any more. Its history is kept.');
    const same = list.flatMap((e) => (e.row && e.row.video === r.video && !e.row.missing ? [e.row] : []));
    const queue = same.some((x) => x.id === r.id) ? same : [r];
    if (r.video) invoke('play', { queue: queue.map((x) => x.id), at: queue.findIndex((x) => x.id === r.id), from }).catch(say);
    else {
      const rows = view.t === 'folder' ? inPageOrder(lib, queue) : queue;
      setViewer({ rows, start: rows.findIndex((x) => x.id === r.id) });
    }
  };
  const acts: Acts = {
    open: (i) => { const e = list[i]; if (!e) return; if (e.folder) go({ t: 'folder', id: e.folder.id }); else { setFocus(i); openRow(e.row); } },
    info: (i) => { const r = list[i]?.row; if (r) { setFocus(i); setDetail(detail === r.id ? null : r.id); } },
    menu: (i, x, y) => { setFocus(i); setMenu({ i, x, y }); },
  };
  const menuItems = (i: number): MenuItem[] => {
    const e = list[i];
    if (!e) return [];
    if (e.folder) return [{ icon: 'folder', label: 'Open', run: () => acts.open(i) }];
    const r = e.row;
    return [
      { icon: 'play', label: r.video ? (r.resume > 5 ? 'Resume' : 'Play') : 'Open', keys: 'Enter', run: () => openRow(r) },
      ...(r.video ? [{ icon: 'undo', label: 'Play from the start', run: () => openRow(r, 0) }, { icon: 'external', label: 'Open in Dōga', run: () => invoke('open_doga', { file: r.id }).catch(say) }] as MenuItem[] : []),
      '-',
      { icon: 'info', label: 'Details', keys: 'I', run: () => setDetail(r.id) },
      { icon: r.fav ? 'heart-on' : 'heart', label: r.fav ? 'Remove from favorites' : 'Add to favorites', run: () => invoke('set_favorite', { item: r.item, on: !r.fav }).catch(say) },
      { icon: 'plus', label: 'Add one to the O-count', run: () => invoke('count_o', { item: r.item, up: true }).catch(say) },
      '-',
      { icon: 'folder', label: 'Go to its folder', run: () => go({ t: 'folder', id: r.folder }) },
      { icon: 'external', label: 'Show in File Explorer', run: () => invoke('show_in_folder', { file: r.id }).catch(say) },
    ];
  };

  const addFolder = async () => {
    const path = await pickFolder({ directory: true, title: 'Add a folder to Hizou' });
    if (typeof path !== 'string') return;
    // The page reloads so the new folder's pictures can be shown; the scan starts from there.
    try { await invoke('add_root', { path }); await invoke('remap'); } catch (e) { say(e); }
  };
  const afterImport = async () => { await invoke('remap'); };

  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key === 'F9') { e.preventDefault(); invoke('hide'); }
      else if (e.ctrlKey && e.key === 'f') { e.preventDefault(); find.current?.select(); }
      else if (e.altKey && e.key === 'ArrowLeft') { e.preventDefault(); back(); }
      else if (['F5', 'F3', 'F7'].includes(e.key) || (e.ctrlKey && ['r', 'p', 'g', 'j', 'u'].includes(e.key))) e.preventDefault(); // browser keys
      else if (!(e.target as HTMLElement).closest('input,select,textarea,.hz-cover') && !viewer && !menu) {
        if (e.key === 'Backspace') back();
        if (e.key === 'Escape') setDetail(null);
      }
    };
    const mouse = (e: MouseEvent) => { if (e.button === 3) { e.preventDefault(); if (!viewer) back(); } };
    addEventListener('keydown', key); addEventListener('mouseup', mouse);
    return () => { removeEventListener('keydown', key); removeEventListener('mouseup', mouse); };
  });

  if (empty) return <>{<Welcome busy={!!job} after={afterImport} addFolder={addFolder} say={say} />}{job && <div className="hz-toast">{job.what}{job.total > 0 && ` ${job.done.toLocaleString()} of ${job.total.toLocaleString()}`}</div>}{toast && !job && <div className="hz-toast">{toast}</div>}</>;
  if (!lib) return toast ? <div className="hz-toast">{toast}</div> : null;

  const folder = view.t === 'folder' ? lib.folders.get(view.id) : undefined;
  const trail: Folder[] = [];
  for (let f = folder; f; f = f.parent == null ? undefined : lib.folders.get(f.parent)) trail.unshift(f);
  const title = NAV.find((n) => n[0] === view.t)?.[2] ?? (view.t === 'stats' ? 'Stats' : view.t === 'settings' ? 'Settings' : view.t === 'collection' ? lib.collections.find((c) => c.id === view.id)?.name : view.t === 'tag' ? lib.tags.find((t) => t.id === view.id)?.name : '');
  const browsing = view.t !== 'stats' && view.t !== 'settings';
  const inFolders = view.t === 'folder' || view.t === 'folders';
  const filtering = JSON.stringify(filter) !== JSON.stringify(NO_FILTER);
  const files = list.filter((e) => e.row).length;
  const shown = detail != null ? byId.get(detail) : undefined;
  const usedTags = lib.tags.filter((t) => [...lib.tagged.values()].some((s) => s.has(t.id)));

  return (
    <div className="hz-app">
      <nav className="hz-side">
        <div className="hz-side-scroll">
          {NAV.map(([t, icon, name]) => <button key={t} type="button" className={cx('hz-nav', view.t === t && 'on')} onClick={() => go({ t } as View)}><Icon name={icon} /><span>{name}</span></button>)}
          <button type="button" className={cx('hz-nav hz-head', view.t === 'folders' && 'on')} onClick={() => go({ t: 'folders' })}><Icon name="folder" /><span>Folders</span></button>
          {lib.top.map((f) => <Tree key={f.id} f={f} depth={0} view={view} go={go} openIds={new Set(tree)} toggle={(id) => setTree(tree.includes(id) ? tree.filter((x) => x !== id) : [...tree, id])} />)}
          {lib.collections.length > 0 && <div className="hz-label">Collections</div>}
          {lib.collections.map((c) => <button key={c.id} type="button" className={cx('hz-nav', view.t === 'collection' && view.id === c.id && 'on')} onClick={() => go({ t: 'collection', id: c.id })}><Icon name="stack" /><span>{c.name}</span></button>)}
          {usedTags.length > 0 && <div className="hz-label">Tags</div>}
          {usedTags.map((t) => <button key={t.id} type="button" className={cx('hz-nav', view.t === 'tag' && view.id === t.id && 'on')} onClick={() => go({ t: 'tag', id: t.id })}><Icon name="tag" /><span>{t.name}</span></button>)}
        </div>
        {job && <div className="hz-job"><span>{job.what}{job.total > 0 && ` ${job.done.toLocaleString()} / ${job.total.toLocaleString()}`}</span><i style={{ width: job.total ? `${(job.done / job.total) * 100}%` : '100%' }} /></div>}
        <div className="hz-foot">
          {update?.ready && <button type="button" className="hz-nav hz-update" title="Hizou closes, updates and opens again" onClick={() => invoke('install_update').catch(say)}><Icon name="downward" /><span>Update to {update.ready}</span></button>}
          <button type="button" className={cx('hz-nav', view.t === 'stats' && 'on')} onClick={() => go({ t: 'stats' })}><Icon name="chart" /><span>Stats</span></button>
          <button type="button" className={cx('hz-nav', view.t === 'settings' && 'on')} onClick={() => go({ t: 'settings' })}><Icon name="settings" /><span>Settings</span></button>
          {lib.hasPin && <button type="button" className="hz-nav" onClick={() => (lib.locked ? setAsking(true) : invoke('lock').then(() => { setView({ t: 'videos' }); setPast([]); setDetail(null); reload(); }))}><Icon name="lock" /><span>{lib.locked ? 'Unlock' : 'Lock'}</span></button>}
        </div>
      </nav>
      <main className="hz-main">
        <header className="hz-bar">
          <IconButton icon="back" label="Back" disabled={!past.length} onClick={back} />
          <div className="hz-trail">{inFolders ? <><button type="button" onClick={() => go({ t: 'folders' })}>Folders</button>{trail.map((f) => <React.Fragment key={f.id}><Icon name="next" size={12} /><button type="button" onClick={() => go({ t: 'folder', id: f.id })}>{f.name}</button></React.Fragment>)}</> : <b>{title}</b>}
            {browsing && <span className="hz-n">{[list.length > files && many(list.length - files, 'folder'), (files > 0 || list.length === 0) && many(files, 'file')].filter(Boolean).join(', ')}</span>}</div>
          {browsing && <label className="hz-search"><Icon name="search" size={16} /><input ref={find} value={search} placeholder={folder ? `Search in ${folder.name}` : 'Search'} aria-label="Search" onChange={(e) => { setSearch(e.target.value); setFocus(-1); }} onKeyDown={(e) => { if (e.key === 'Escape') { setSearch(''); e.currentTarget.blur(); } }} /></label>}
        </header>
        {browsing && <div className="hz-tools">
          {view.t !== 'recent' && <><Pick label="Sort by" value={sort.by} options={SORTS} onChange={(by) => setSort({ by, desc: by !== 'name', seed: Date.now() % 1e9 })} />
            <IconButton icon={sort.by === 'random' ? 'undo' : sort.desc ? 'downward' : 'up'} label={sort.by === 'random' ? 'Shuffle again' : sort.by === 'name' ? (sort.desc ? 'Z to A' : 'A to Z') : /^(modified|created|added|played)$/.test(sort.by) ? (sort.desc ? 'Newest first' : 'Oldest first') : sort.desc ? 'Highest first' : 'Lowest first'}
              onClick={() => setSort({ ...sort, desc: !sort.desc, seed: Date.now() % 1e9 })} /></>}
          {inFolders && <label className="hz-check"><input type="checkbox" checked={deep} onChange={(e) => setDeep(e.target.checked)} />Include subfolders</label>}
          <span className="hz-gap" />
          <Button variant="ghost" icon="filter" aria-expanded={filters} className={cx(filtering && 'hz-hot')} onClick={() => setFilters(!filters)}>{filtering ? 'Filtered' : 'Filter'}</Button>
          {mode === 'grid' && <input type="range" className="hz-size" min={140} max={460} step={10} value={size} aria-label="Thumbnail size" title="Thumbnail size" onChange={(e) => setSize(+e.target.value)} />}
          <IconButton icon="grid" label="Grid" active={mode === 'grid'} onClick={() => setMode('grid')} /><IconButton icon="list" label="List" active={mode === 'list'} onClick={() => setMode('list')} />
        </div>}
        {browsing && filters && <div className="hz-tools hz-filters">
          <Pick label="Type" value={filter.kind} options={{ all: 'Any', video: 'Videos', image: 'Images' }} onChange={(kind) => setFilter({ ...filter, kind })} />
          <Pick label="Played" value={filter.played} options={{ all: 'Any', yes: 'Played', no: 'Never played' }} onChange={(played) => setFilter({ ...filter, played })} />
          <Pick label="Length" value={filter.length} options={{ all: 'Any', short: 'Under 5 min', medium: '5 to 20 min', long: 'Over 20 min' }} onChange={(length) => setFilter({ ...filter, length })} />
          <Pick label="Quality" value={filter.quality} options={{ all: 'Any', 720: '720p and up', 1080: '1080p and up', 2160: '4K' }} onChange={(quality) => setFilter({ ...filter, quality: String(quality) })} />
          {usedTags.length > 0 && <Pick label="Tag" value={String(filter.tag)} options={{ 0: 'Any', ...Object.fromEntries(usedTags.map((t) => [t.id, t.name])) } as Record<string, string>} onChange={(t) => setFilter({ ...filter, tag: Number(t) })} />}
          <label className="hz-check"><input type="checkbox" checked={filter.missing} onChange={(e) => setFilter({ ...filter, missing: e.target.checked })} />Missing files</label>
          {filtering && <Button variant="ghost" onClick={() => setFilter(NO_FILTER)}>Clear</Button>}
        </div>}
        <div className="hz-body">
          {view.t === 'stats' ? <Stats lib={lib} say={say} open={(r) => setDetail(r.id)} />
            : view.t === 'settings' ? <Settings {...{ lib, theme, setTheme, addFolder, reload, say, update, setUpdate }} busy={!!job} scan={() => scan(true)} after={afterImport} />
              : list.length ? <Browse {...{ lib, list, size, mode, sort, acts, focus, setFocus }} place={viewKey(view)} onSort={pickSort} />
                : <div className="hz-none"><p>{typed || filtering ? 'Nothing matches.' : view.t === 'favorites' ? 'Nothing here yet. Right-click a video or image to add it.' : 'Nothing here yet.'}</p></div>}
          {shown && <Details lib={lib} row={shown} reload={reload} say={say} onClose={() => setDetail(null)} play={(from) => openRow(shown, from)} />}
        </div>
      </main>
      {menu && <Menu x={menu.x} y={menu.y} items={menuItems(menu.i)} onDone={() => setMenu(null)} />}
      {viewer && <Viewer lib={lib} {...viewer} say={say} onClose={(r) => { setViewer(null); setFocus(list.findIndex((e) => e.row?.id === r.id)); }} />}
      {asking && <Dialog title="Unlock private folders" onClose={() => { setAsking(false); setWrong(''); }}>
        <form onSubmit={(e) => { e.preventDefault(); const pin = String(new FormData(e.currentTarget).get('pin')); invoke('unlock', { pin }).then(() => { setAsking(false); setWrong(''); reload(); }, (x) => setWrong(String(x))); }}>
          <input className="hz-input" name="pin" type="password" autoFocus aria-label="PIN" placeholder="PIN" />{wrong && <p role="alert" className="hz-wrong">{wrong}</p>}<div className="hz-row"><Button variant="primary" type="submit">Unlock</Button></div></form></Dialog>}
      {toast && <div className="hz-toast" role="status">{toast}</div>}
    </div>
  );
}
