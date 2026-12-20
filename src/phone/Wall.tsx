// A page of the library: its bar with search, the wall of pictures below, and the sheets that go with it.
import { invoke } from '@tauri-apps/api/core';
import { useEffect, useMemo, useRef, useState } from 'react';
import type { Mode } from '../layout';
import { entries, many, NO_FILTER, SORTS, viewKey, type Filter, type Library, type Sort, type SortKey, type View } from '../model';
import { suggest } from '../Tags';
import { Button, cx, Icon, IconButton, type IconName } from '../ui';
import { Grid } from './Grid';
import { Choice } from './Sheet';

export type Place = View | { t: 'hall' } | { t: 'search' } | { t: 'bin' };
/** A page, and what was typed and chosen on it, so going back finds it as it was. */
export type Page = { v: Place; text: string; filter: Filter; /** The picture you were on when you closed it. */ seen: number };
export const page = (v: Place): Page => ({ v, text: '', filter: NO_FILTER, seen: -1 });
export const BAR: Array<[Place, IconName, string]> = [[{ t: 'hall' }, 'gate', 'Hall'], [{ t: 'videos' }, 'film', 'Videos'], [{ t: 'images' }, 'image', 'Images'], [{ t: 'folders' }, 'folder', 'Folders'], [{ t: 'search' }, 'search', 'Search']];
const SIZES: Array<[number, string]> = [[84, 'Small'], [112, 'Medium'], [168, 'Large']];
const NAMES: Partial<Record<Place['t'], string>> = { videos: 'Videos', images: 'Images', continue: 'Continue watching', recent: 'Recently played', favorites: 'Favorites', folders: 'Folders', like: 'More like this' };
/** Nothing chosen is always the same object, so it's easy to see. */
const tidy = (f: Filter) => (JSON.stringify(f) === JSON.stringify(NO_FILTER) ? NO_FILTER : f);
type List = ReturnType<typeof entries>;
const count = (list: List) => { const f = list.filter((e) => e.folder).length, n = list.length - f; return [f && many(f, 'folder'), n && many(n, 'file')].filter(Boolean).join(', '); };

export function Wall({ lib, top, change, back, go, list, sort, mode, size, asked, deep, tools, open, hold, picked, setPicked, more, wall, calm }: {
  /** What can be done with the folder this shows, if it's one of the vault's own. */ more: (() => void) | null;
  lib: Library; top: Page; change: (c: Partial<Page>) => void; back: () => void; go: (v: Place) => void; list: List; sort: Sort; mode: Mode; size: number; asked: boolean;
  /** Not one of the pages in the bar, so it needs a way back. */ deep: boolean; tools: () => void; open: (i: number) => void; hold: (i: number) => void;
  /** The files that are selected, by number. */ picked: ReadonlySet<number>; setPicked: (p: ReadonlySet<number>) => void;
  /** Every video in sight moves. */ wall: boolean; /** Nothing lies over it. */ calm: boolean;
}) {
  const { v, text, filter } = top, searching = v.t === 'search', key = viewKey(v as View);
  const [finding, setFinding] = useState(searching || !!text), field = useRef<HTMLInputElement>(null);
  useEffect(() => setFinding(searching || !!text), [key]);
  const title = v.t === 'folder' ? lib.folders.get(v.id)?.name : v.t === 'tag' ? lib.tagById.get(v.id)?.name : v.t === 'collection' ? lib.collections.find((c) => c.id === v.id)?.name : v.t === 'smart' ? lib.smart.find((s) => s.id === v.id)?.name : NAMES[v.t];
  const used = useMemo(() => lib.tags.filter((t) => t.n > 0).sort((a, b) => Number(b.fav) - Number(a.fav) || b.n - a.n), [lib.tags]);
  const ideas = useMemo(() => (text.trim() ? suggest(used.filter((t) => !filter.tags.includes(t.id)), text, 12) : []), [text, used, filter.tags]);
  const hot = tidy({ ...filter, tags: [] }) !== NO_FILTER;
  return (
    <div className="ph-page">
      {picked.size > 0 ? <header className="ph-bar ph-picking"><IconButton icon="close" label="Stop selecting" onClick={() => setPicked(new Set())} /><b role="status">{picked.size.toLocaleString()} selected</b>
        <Button variant="ghost" onClick={() => { const all = list.flatMap((e) => (e.row ? [e.row.id] : [])); setPicked(new Set(all.every((id) => picked.has(id)) ? [] : all)); }}>All</Button></header> : <header className="ph-bar">
        {(deep || (finding && !searching)) && <IconButton icon="back" label="Back" onClick={() => { if (finding && !searching) { setFinding(false); change({ text: '' }); } else back(); }} />}
        {finding ? <label className="ph-find"><Icon name="search" size={18} /><input ref={field} value={text} autoFocus={!searching} enterKeyHint="search" autoComplete="off" autoCapitalize="none" spellCheck={false} aria-label="Search" placeholder={title ? `Search in ${title}` : 'Names and tags'}
          onChange={(e) => change({ text: e.target.value })} onKeyDown={(e) => { if (e.key === 'Enter') e.currentTarget.blur(); }} />
          {text && <IconButton icon="close" label="Clear" onClick={() => { change({ text: '' }); field.current?.focus(); }} />}</label>
          : <b className={cx(!deep && 'first')}>{title}</b>}
        {!finding && <IconButton icon="search" label="Search here" onClick={() => setFinding(true)} />}
        <IconButton icon="filter" label="Sort and filter" className={cx(hot && 'hz-hot')} onClick={tools} />
        {more && <IconButton icon="more" label="This folder" onClick={more} />}
      </header>}
      {(ideas.length > 0 || filter.tags.length > 0) && <div className="ph-ideas">
        {filter.tags.map((id) => <button key={id} type="button" className="on" aria-label={`Without ${lib.tagById.get(id)?.name} again`} onClick={() => change({ filter: tidy({ ...filter, tags: filter.tags.filter((x) => x !== id) }) })}>{lib.tagById.get(id)?.name}<Icon name="close" size={14} /></button>)}
        {ideas.map((t) => <button key={t.id} type="button" onClick={() => change({ text: '', filter: { ...filter, tags: [...filter.tags, t.id] } })}>{t.name}<em>{t.n.toLocaleString()}</em></button>)}</div>}
      {searching && !asked ? <div className="ph-scroll ph-doc"><Shelf {...{ lib, go }} />
        {used.length > 0 ? <section><h2>Tags</h2><div className="ph-tags">{used.slice(0, 300).map((t) => <button key={t.id} type="button" className={cx(t.kind === 1 && 'who')} onClick={() => go({ t: 'tag', id: t.id })}>{t.name}<em>{t.n.toLocaleString()}</em></button>)}</div>
          {used.length > 300 && <p>These are the 300 most used. Search for any of the other {(used.length - 300).toLocaleString()}.</p>}</section>
          : <section><p>Tags show up here once your library has some.</p></section>}</div>
        : list.length ? <Grid {...{ lib, list, size, mode, sort, picked, wall, calm }} seen={top.seen} place={key + (asked ? '?' : '')} acts={{ open, hold }} head={<p className="ph-count">{count(list)}</p>} />
        : <div className="hz-none"><p>{asked ? 'Nothing here fits that.' : v.t === 'favorites' ? 'What you give a heart ends up here.' : v.t === 'continue' ? 'Videos you stop halfway wait here.' : more ? 'Nothing in here yet. Select photos or videos in your other folders, then tap “To vault”.' : 'There is nothing here.'}</p></div>}
    </div>
  );
}

/** What isn't in the bar. */
function Shelf({ lib, go }: { lib: Library; go: (v: Place) => void }) {
  const list: Array<[Place, IconName, string]> = [[{ t: 'recent' }, 'history', 'Recently played'], [{ t: 'continue' }, 'resume', 'Continue watching'], [{ t: 'favorites' }, 'heart', 'Favorites'], [{ t: 'bin' }, 'trash', 'Bin'],
    ...lib.collections.map((c): [Place, IconName, string] => [{ t: 'collection', id: c.id }, 'stack', c.name]), ...lib.smart.map((s): [Place, IconName, string] => [{ t: 'smart', id: s.id }, 'spark', s.name])];
  return <section className="ph-shelf">{list.map(([to, icon, name]) => <button key={viewKey(to as View)} type="button" onClick={() => go(to)}><Icon name={icon} /><span>{name}</span></button>)}</section>;
}

export function Tools({ lib, sort, setSort, mode, setMode, size, setSize, wall, setWall, filter, setFilter, count }: { lib: Library; sort: Sort; setSort: (s: Sort) => void; mode: Mode; setMode: (m: Mode) => void; size: number; setSize: (n: number) => void; wall: boolean; setWall: (on: boolean) => void; filter: Filter; setFilter: (f: Filter) => void; count: number }) {
  const set = (c: Partial<Filter>) => setFilter(tidy({ ...filter, ...c }));
  const pick = (by: SortKey) => setSort({ by, desc: sort.by === by ? !sort.desc : by !== 'name', seed: Date.now() % 1e9 });
  const looks = useMemo(() => lib.rows.some((r) => r.real != null), [lib.rows]);
  return (
    <><div className="ph-choice"><span>Sort by</span><div>{(Object.keys(SORTS) as SortKey[]).map((k) => <button key={k} type="button" aria-pressed={sort.by === k} onClick={() => pick(k)}>{SORTS[k]}{sort.by === k && k !== 'random' && <Icon name={sort.desc ? 'downward' : 'up'} size={14} />}</button>)}</div></div>
      <Choice label="Pictures" value={mode === 'flow' ? 'flow' : 'grid'} options={[['grid', 'All the same size'], ['flow', 'In their own shape']]} onChange={setMode} />
      <Choice label="Size" value={size} options={SIZES} onChange={setSize} />
      <Choice label="Videos" value={wall ? 1 : 0} options={[[0, 'Show their cover'], [1, 'All move at once']]} onChange={(v) => setWall(!!v)} />
      <Choice label="Show" value={filter.kind} options={[['all', 'Everything'], ['video', 'Videos'], ['image', 'Images']]} onChange={(kind) => set({ kind })} />
      {looks && <Choice label="Look" value={filter.look} options={[['all', 'Any'], ['drawn', 'Drawn'], ['real', 'Real']]} onChange={(look) => set({ look })} />}
      <Choice label="Played" value={filter.played} options={[['all', 'Any'], ['no', 'Not yet'], ['yes', 'Played']]} onChange={(played) => set({ played })} />
      <Choice label="Length" value={filter.length} options={[['all', 'Any'], ['short', 'Under 5 min'], ['medium', '5 to 20 min'], ['long', 'Over 20 min']]} onChange={(length) => set({ length })} />
      <Choice label="Quality" value={filter.quality} options={[['all', 'Any'], ['720', '720p and up'], ['1080', '1080p and up'], ['2160', '4K']]} onChange={(quality) => set({ quality })} />
      <p className="ph-small" role="status">{many(count, 'match', 'matches')}</p></>
  );
}

export function Pin({ done }: { done: () => void }) {
  const [pin, setPin] = useState(''), [wrong, setWrong] = useState('');
  return <form className="ph-form" onSubmit={(e) => { e.preventDefault(); invoke('unlock', { pin }).then(done, (x) => { setWrong(String(x)); setPin(''); }); }}>
    <input className="hz-input" type="password" autoComplete="off" aria-label="PIN" placeholder="PIN" autoFocus value={pin} onChange={(e) => { setPin(e.target.value); setWrong(''); }} /><Button variant="primary" type="submit" disabled={!pin}>Unlock</Button><p role="alert" className="hz-wrong">{wrong}</p></form>;
}
