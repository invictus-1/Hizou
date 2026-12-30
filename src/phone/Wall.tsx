// A page of the library: its bar with search, the wall of pictures below, and the sheets that go with it.
import { invoke } from '@tauri-apps/api/core';
import { useEffect, useMemo, useRef, useState } from 'react';
import type { Mode } from '../layout';
import { entries, many, NO_FILTER, SORTS, viewKey, type Filter, type Folder, type Library, type Sort, type SortKey, type View } from '../model';
import { left, type Out } from '../Subs';
import { suggest } from '../Tags';
import { Button, cx, Icon, IconButton, type IconName } from '../ui';
import { Grid } from './Grid';
import { Choice } from './Sheet';
import { lang, said, tr, trn } from '../words';

export type Place = View | { t: 'hall' } | { t: 'search' } | { t: 'bin' };
/** A page, and what was typed and chosen on it, so going back finds it as it was. */
export type Page = { v: Place; text: string; filter: Filter; /** The picture you were on when you closed it. */ seen: number };
export const page = (v: Place): Page => ({ v, text: '', filter: NO_FILTER, seen: -1 });
export const BAR: Array<[Place, IconName, string]> = [[{ t: 'hall' }, 'gate', tr('Hall')], [{ t: 'videos' }, 'film', tr('Videos')], [{ t: 'images' }, 'image', tr('Images')], [{ t: 'folders' }, 'folder', tr('Folders')], [{ t: 'search' }, 'search', tr('Search')]];
const SIZES: Array<[number, string]> = [[84, tr('Small')], [112, tr('Medium')], [168, tr('Large')]];
const NAMES: Partial<Record<Place['t'], string>> = { videos: tr('Videos'), images: tr('Images'), continue: tr('Continue watching'), recent: tr('Recently played'), favorites: tr('Favorites'), folders: tr('Folders'), like: tr('More like this') };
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
      {picked.size > 0 ? <header className="ph-bar ph-picking"><IconButton icon="close" label={tr('Stop selecting')} onClick={() => setPicked(new Set())} /><b role="status">{trn('{n} selected', picked.size)}</b>
        <Button variant="ghost" onClick={() => { const all = list.flatMap((e) => (e.row ? [e.row.id] : [])); setPicked(new Set(all.every((id) => picked.has(id)) ? [] : all)); }}>{tr('All')}</Button></header> : <header className="ph-bar">
        {(deep || (finding && !searching)) && <IconButton icon="back" label={tr('Back')} onClick={() => { if (finding && !searching) { setFinding(false); change({ text: '' }); } else back(); }} />}
        {finding ? <label className="ph-find"><Icon name="search" size={18} /><input ref={field} value={text} autoFocus={!searching} enterKeyHint="search" autoComplete="off" autoCapitalize="none" spellCheck={false} aria-label={tr('Search')} placeholder={title ? tr('Search in {title}', { title }) : tr('Names and tags')}
          onChange={(e) => change({ text: e.target.value })} onKeyDown={(e) => { if (e.key === 'Enter') e.currentTarget.blur(); }} />
          {text && <IconButton icon="close" label={tr('Clear')} onClick={() => { change({ text: '' }); field.current?.focus(); }} />}</label>
          : <b className={cx(!deep && 'first')}>{title}</b>}
        {!finding && <IconButton icon="search" label={tr('Search here')} onClick={() => setFinding(true)} />}
        <IconButton icon="filter" label={tr('Sort and filter')} className={cx(hot && 'hz-hot')} onClick={tools} />
        {more && <IconButton icon="more" label={tr('This folder')} onClick={more} />}
      </header>}
      {(ideas.length > 0 || filter.tags.length > 0) && <div className="ph-ideas">
        {filter.tags.map((id) => <button key={id} type="button" className="on" aria-label={tr('Without {name} again', { name: lib.tagById.get(id)?.name })} onClick={() => change({ filter: tidy({ ...filter, tags: filter.tags.filter((x) => x !== id) }) })}>{lib.tagById.get(id)?.name}<Icon name="close" size={14} /></button>)}
        {ideas.map((t) => <button key={t.id} type="button" onClick={() => change({ text: '', filter: { ...filter, tags: [...filter.tags, t.id] } })}>{t.name}<em>{t.n.toLocaleString(lang)}</em></button>)}</div>}
      {searching && !asked ? <div className="ph-scroll ph-doc"><Shelf {...{ lib, go }} />
        {used.length > 0 ? <section><h2>{tr('Tags')}</h2><div className="ph-tags">{used.slice(0, 300).map((t) => <button key={t.id} type="button" className={cx(t.kind === 1 && 'who')} onClick={() => go({ t: 'tag', id: t.id })}>{t.name}<em>{t.n.toLocaleString(lang)}</em></button>)}</div>
          {used.length > 300 && <p>{tr('These are the 300 most used. Search for any of the other {n}.', { n: used.length - 300 })}</p>}</section>
          : <section><p>{tr('Tags show up here once your library has some.')}</p></section>}</div>
        : list.length ? <Grid {...{ lib, list, size, mode, sort, picked, wall, calm }} seen={top.seen} place={key + (asked ? '?' : '')} acts={{ open, hold }} head={<p className="ph-count">{count(list)}</p>} />
        : <div className="hz-none"><p>{asked ? tr('Nothing here fits that.') : v.t === 'favorites' ? tr('What you give a heart ends up here.') : v.t === 'continue' ? tr('Videos you stop halfway wait here.') : more ? tr('Nothing in here yet. Select photos or videos in your other folders, then tap “To vault”.') : tr('There is nothing here.')}</p></div>}
    </div>
  );
}

/** What isn't in the bar. */
function Shelf({ lib, go }: { lib: Library; go: (v: Place) => void }) {
  const list: Array<[Place, IconName, string]> = [[{ t: 'recent' }, 'history', tr('Recently played')], [{ t: 'continue' }, 'resume', tr('Continue watching')], [{ t: 'favorites' }, 'heart', tr('Favorites')], [{ t: 'bin' }, 'trash', tr('Bin')],
    ...lib.collections.map((c): [Place, IconName, string] => [{ t: 'collection', id: c.id }, 'stack', c.name]), ...lib.smart.map((s): [Place, IconName, string] => [{ t: 'smart', id: s.id }, 'spark', s.name])];
  return <section className="ph-shelf">{list.map(([to, icon, name]) => <button key={viewKey(to as View)} type="button" onClick={() => go(to)}><Icon name={icon} /><span>{name}</span></button>)}</section>;
}

export function Tools({ lib, sort, setSort, mode, setMode, size, setSize, wall, setWall, subs, setSubs, folder, out, choose, filter, setFilter, count }: { lib: Library; sort: Sort; setSort: (s: Sort) => void; mode: Mode; setMode: (m: Mode) => void; size: number; setSize: (n: number) => void; wall: boolean; setWall: (on: boolean) => void; /** A folder shows what's in its subfolders too. */ subs: boolean; setSubs: (on: boolean) => void; /** The one in front, if there are others in it. */ folder: Folder | null; out: Out; /** Which of them. */ choose: () => void; filter: Filter; setFilter: (f: Filter) => void; count: number }) {
  const set = (c: Partial<Filter>) => setFilter(tidy({ ...filter, ...c }));
  const pick = (by: SortKey) => setSort({ by, desc: sort.by === by ? !sort.desc : by !== 'name', seed: Date.now() % 1e9 });
  const looks = useMemo(() => lib.rows.some((r) => r.real != null), [lib.rows]);
  return (
    <><div className="ph-choice"><span>{tr('Sort by')}</span><div>{(Object.keys(SORTS) as SortKey[]).map((k) => <button key={k} type="button" aria-pressed={sort.by === k} onClick={() => pick(k)}>{SORTS[k]}{sort.by === k && k !== 'random' && <Icon name={sort.desc ? 'downward' : 'up'} size={14} />}</button>)}</div></div>
      <Choice label={tr('Pictures')} value={mode === 'flow' ? 'flow' : 'grid'} options={[['grid', tr('All the same size')], ['flow', tr('In their own shape')]]} onChange={setMode} />
      <Choice label={tr('Size')} value={size} options={SIZES} onChange={setSize} />
      <Choice label={tr('Videos')} value={wall ? 1 : 0} options={[[0, tr('Show their cover')], [1, tr('All move at once')]]} onChange={(v) => setWall(!!v)} />
      <Choice label={tr('Subfolders')} value={subs ? 1 : 0} options={[[1, tr('Show their files too')], [0, tr('Only as folders')]]} onChange={(v) => setSubs(!!v)} />
      {folder && subs && <Button className={cx('ph-wide', left(folder, out) > 0 && 'hz-hot')} icon="folder" onClick={choose}>{left(folder, out) ? tr('Left out: {n}', { n: left(folder, out) }) : tr('Leave some out')}</Button>}
      <Choice label={tr('Show')} value={filter.kind} options={[['all', tr('Everything')], ['video', tr('Videos')], ['image', tr('Images')]]} onChange={(kind) => set({ kind })} />
      {looks && <Choice label={tr('Look')} value={filter.look} options={[['all', tr('Any')], ['drawn', tr('Drawn')], ['real', tr('Real')]]} onChange={(look) => set({ look })} />}
      <Choice label={tr('Played')} value={filter.played} options={[['all', tr('Any')], ['no', tr('Not yet')], ['yes', tr('Played')]]} onChange={(played) => set({ played })} />
      <Choice label={tr('Length')} value={filter.length} options={[['all', tr('Any')], ['short', tr('Under 5 min')], ['medium', tr('5 to 20 min')], ['long', tr('Over 20 min')]]} onChange={(length) => set({ length })} />
      <Choice label={tr('Quality')} value={filter.quality} options={[['all', tr('Any')], ['720', tr('720p and up')], ['1080', tr('1080p and up')], ['2160', '4K']]} onChange={(quality) => set({ quality })} />
      <p className="ph-small" role="status">{many(count, 'match')}</p></>
  );
}

export function Pin({ done }: { done: () => void }) {
  const [pin, setPin] = useState(''), [wrong, setWrong] = useState('');
  return <form className="ph-form" onSubmit={(e) => { e.preventDefault(); invoke('unlock', { pin }).then(done, (x) => { setWrong(said(x)); setPin(''); }); }}>
    <input className="hz-input" type="password" autoComplete="off" aria-label={tr('PIN')} placeholder={tr('PIN')} autoFocus value={pin} onChange={(e) => { setPin(e.target.value); setWrong(''); }} /><Button variant="primary" type="submit" disabled={!pin}>{tr('Unlock')}</Button><p role="alert" className="hz-wrong">{wrong}</p></form>;
}
