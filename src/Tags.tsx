// Tags: the box that suggests them, the search bar with its chips, and the Tags page.
import { invoke } from '@tauri-apps/api/core';
import React, { useDeferredValue, useEffect, useMemo, useState } from 'react';
import { bytes, many, type Filter, type Library, type Tag } from './model';
import type { Say } from './Panels';
import { Button, cx, Dialog, Icon, IconButton, Menu } from './ui';
import { lang, said, sentences, tr, trn } from './words';

/** Tags that fit what's typed: exact first, then the start of any word, the most used first. */
export function suggest(list: Tag[], typed: string, max = 8) {
  const q = typed.trim().toLowerCase();
  if (!q) return [];
  const rank = (t: Tag) => { const n = t.name.toLowerCase(); return n === q ? 0 : n.startsWith(q) ? 1 : n.includes(' ' + q) || n.includes('(' + q) ? 2 : q.length > 2 && n.includes(q) ? 3 : 9; };
  return list.map((t) => ({ t, r: rank(t) })).filter((x) => x.r < 9).sort((a, b) => a.r - b.r || b.t.n - a.t.n).slice(0, max).map((x) => x.t);
}

/** A text box that suggests tags. Enter takes the highlighted one, or with `fresh` what's typed. */
export function TagBox({ list, value, onChange, onPick, fresh, up, placeholder, label, inputRef, className, autoFocus }: {
  list: Tag[]; value: string; onChange: (v: string) => void; onPick: (name: string, tag?: Tag) => void; fresh?: boolean; up?: boolean;
  placeholder: string; label: string; inputRef?: React.Ref<HTMLInputElement>; className?: string; autoFocus?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const [at, setAt] = useState(-1);
  const typed = value.replace(/^-/, '');
  const found = useMemo(() => (open ? suggest(list, typed) : []), [open, list, typed]);
  const take = (t?: Tag) => { onPick(t ? t.name : value.trim(), t); setAt(-1); };
  const key = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.nativeEvent.isComposing) return; // still choosing kanji
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      if (found.length) setAt((at + (e.key === 'ArrowDown' ? 1 : at < 0 ? 0 : -1) + found.length) % found.length);
    } else if (e.key === 'Enter' && found[at]) { e.preventDefault(); take(found[at]); }
    else if (e.key === 'Enter' && fresh && value.trim()) { e.preventDefault(); take(); }
    else if (e.key === 'Escape') { e.stopPropagation(); if (value) onChange(''); else e.currentTarget.blur(); }
  };
  return (
    <div className={cx('hz-tagbox', className)}>
      <input ref={inputRef} value={value} placeholder={placeholder} aria-label={label} autoFocus={autoFocus} spellCheck={false} role="combobox" aria-expanded={found.length > 0}
        onChange={(e) => { onChange(e.target.value); setAt(-1); setOpen(true); }} onFocus={() => setOpen(true)} onBlur={() => setOpen(false)} onKeyDown={key} />
      {found.length > 0 && <div className={cx('gz-menu hz-suggest', up && 'hz-suggest-up')} role="listbox" onMouseDown={(e) => e.preventDefault()}>
        {found.map((t, i) => <button key={t.id} type="button" role="option" tabIndex={-1} aria-selected={i === at} className="gz-menu-item" onClick={() => take(t)}>
          <span className="gz-menu-item-label">{value.startsWith('-') ? tr('Without {name}', { name: t.name }) : t.name}</span><em>{t.n.toLocaleString(lang)}</em></button>)}
      </div>}
    </div>
  );
}

/** Searches names and folders as you type. Picking a suggested tag turns it into a chip. */
export function Search({ lib, filter, setFilter, text, setText, where, inputRef }: {
  lib: Library; filter: Filter; setFilter: (f: Filter) => void; text: string; setText: (t: string) => void; where?: string; inputRef: React.Ref<HTMLInputElement>;
}) {
  const chip = (id: number, key: 'tags' | 'not') => {
    const name = lib.tagById.get(id)?.name ?? '';
    return <button key={key + id} type="button" className={cx('hz-chip', key === 'not' && 'hz-chip-not')} title={tr('Remove from the search')} aria-label={tr('Remove {name} from the search', { name })}
      onClick={() => setFilter({ ...filter, [key]: filter[key].filter((x) => x !== id) })}>{key === 'not' && 'not '}{name}<Icon name="close" size={12} /></button>;
  };
  const list = useMemo(() => lib.tags.filter((t) => t.n && !filter.tags.includes(t.id) && !filter.not.includes(t.id)), [lib.tags, filter]);
  return (
    <div className="hz-search"><Icon name="search" size={16} />
      {filter.tags.map((id) => chip(id, 'tags'))}{filter.not.map((id) => chip(id, 'not'))}
      <TagBox list={list} value={text} onChange={setText} inputRef={inputRef} label={tr('Search')} placeholder={where ? tr('Search in {where}', { where }) : tr('Search names and tags')}
        onPick={(_, t) => { if (!t) return; const key = text.startsWith('-') ? 'not' : 'tags'; setFilter({ ...filter, [key]: [...filter[key], t.id] }); setText(''); }} />
    </div>
  );
}

/* ---------- The tagger ---------- */
export type TaggerNow = { phase: '' | 'downloading' | 'tagging' | 'waiting'; done: number; total: number; error: string | null };
type Status = { on: boolean; ready: boolean; left: number; stash: number; now: TaggerNow };

export const taggerText = (n: TaggerNow) => (n.phase === 'downloading' ? tr('Downloading the tagger: {done} of {total}', { done: bytes(n.done), total: bytes(n.total) })
  : n.phase === 'waiting' ? tr('Tagging waits for your video or game') : n.phase === 'tagging' ? tr('Tagging {done} / {total}', { done: n.done, total: n.total }) : '');

function Tagger({ s, now, set }: { s: Status; now: TaggerNow; set: (on: boolean) => void }) {
  return (
    <section className="hz-tagger">
      <div>
        <h2>{!s.on ? tr('Automatic tags') : now.phase ? taggerText(now) : now.error ? tr('Tagging stopped') : s.left ? trn('{n} files left to tag', s.left) : tr('Everything is tagged')}</h2>
        <p role="status">{s.on && now.error ? said(now.error) : s.on && !now.phase ? (s.left ? tr('These start after the next check for changes. Videos need ffmpeg.') : tr('New files are tagged as they come in.'))
          : sentences(tr("Hizou looks at each image and video and tags what's in it: characters, clothes, places and more. It runs on your graphics card and nothing leaves this PC."), !s.ready && tr('The first time, it downloads 1 GB.'))}</p>
      </div>
      {!s.on ? <Button variant="primary" onClick={() => set(true)}>{s.ready ? tr('Carry on tagging') : tr('Tag my library')}</Button>
        : now.error ? <Button variant="primary" onClick={() => set(true)}>{tr('Try again')}</Button> : <Button onClick={() => set(false)}>{now.phase ? tr('Pause') : tr('Turn off')}</Button>}
    </section>
  );
}

/* ---------- The Tags page ---------- */
const SHOWN = 300;

export function TagsPage({ lib, now, go, refresh, say }: { lib: Library; now: TaggerNow; go: (id: number) => void; refresh: () => void; say: Say }) {
  const [q, setQ] = useState('');
  const [status, setStatus] = useState<Status | null>(null);
  const [menu, setMenu] = useState<{ t: Tag; x: number; y: number } | null>(null);
  const [rename, setRename] = useState<Tag | null>(null);
  const [name, setName] = useState('');
  const [clearing, setClearing] = useState(false);
  const [again, setAgain] = useState(false);
  const typed = useDeferredValue(q);
  const ask = () => invoke<Status>('tagger_status').then(setStatus, say);
  useEffect(() => { ask(); }, [now.phase, now.error, lib.tags]);
  const run = (cmd: string, args: object, done?: string) => invoke(cmd, args as any).then(() => { refresh(); if (done) say(done); }, say);

  const used = useMemo(() => lib.tags.filter((t) => t.n > 0).sort((a, b) => b.n - a.n || a.name.localeCompare(b.name)), [lib.tags]);
  const shown = useMemo(() => (typed.trim() ? suggest(used, typed, SHOWN) : used), [used, typed]);
  const removed = lib.tags.filter((t) => t.blocked);
  const groups: Array<[string, Tag[]]> = [[tr('Pinned'), shown.filter((t) => t.fav)], [tr('Characters'), shown.filter((t) => t.kind === 1 && !t.fav)], [tr('Tags'), shown.filter((t) => t.kind !== 1 && !t.fav)]];
  const saveName = (to: string) => {
    if (!rename || !to.trim()) return;
    const other = lib.tags.find((t) => t.id !== rename.id && t.n > 0 && t.name.toLowerCase() === to.trim().toLowerCase());
    run('rename_tag', { id: rename.id, name: to }, other ? tr('{name} is now part of {other}.', { name: rename.name, other: other.name }) : undefined);
    setRename(null);
  };
  return (
    <div className="hz-doc hz-tagpage">
      {status && <Tagger s={status} now={now} set={(on) => invoke('set_tagger', { on }).then(ask, say)} />}
      {used.length > 0 && <div className="hz-row"><input className="hz-input hz-tagfind" value={q} placeholder={tr('Find a tag')} aria-label={tr('Find a tag')} spellCheck={false} onChange={(e) => setQ(e.target.value)} />
        <span className="hz-n">{many(shown.length, 'tag')}</span><span className="hz-gap" />
        {status?.ready && <Button onClick={() => setAgain(true)}>{tr('Tag everything again')}</Button>}
        {!!status?.stash && <Button onClick={() => setClearing(true)}>{tr('Remove old Stash tags')}</Button>}</div>}
      {groups.map(([title, list]) => list.length > 0 && <section key={title}><h2>{title}</h2><div className="hz-tagcloud">
        {list.slice(0, SHOWN).map((t) => (
          <div key={t.id} className="hz-tagitem" onContextMenu={(e) => { e.preventDefault(); setMenu({ t, x: e.clientX, y: e.clientY }); }}>
            <button type="button" onClick={() => go(t.id)}><span>{t.name}</span><em>{t.n.toLocaleString(lang)}</em></button>
            <IconButton icon="settings" label={tr('Change {name}', { name: t.name })} onClick={(e) => { const b = e.currentTarget.getBoundingClientRect(); setMenu({ t, x: b.left, y: b.bottom }); }} />
          </div>))}
      </div>{list.length > SHOWN && <p>{tr('These are the {shown} most used. Type above to find any of the other {n}.', { shown: SHOWN, n: list.length - SHOWN })}</p>}</section>)}
      {removed.length > 0 && <section><h2>{tr('Removed')}</h2><p>{tr("Automatic tagging doesn't use these any more. Click one to allow it again.")}</p>
        <div className="hz-tags">{removed.map((t) => <button key={t.id} type="button" onClick={() => run('block_tag', { id: t.id, on: false })}>{t.name}<Icon name="undo" size={12} /></button>)}</div></section>}
      {menu && <Menu x={menu.x} y={menu.y} onDone={() => setMenu(null)} items={[
        { icon: 'search', label: tr('Show its files'), run: () => go(menu.t.id) },
        { icon: 'stack', label: menu.t.fav ? tr('Unpin from the side') : tr('Pin to the side'), run: () => run('pin_tag', { id: menu.t.id, on: !menu.t.fav }) },
        { icon: 'tag', label: tr('Rename or merge'), run: () => { setRename(menu.t); setName(menu.t.name); } },
        '-',
        { icon: 'close', label: tr('Remove from everything'), run: () => run('block_tag', { id: menu.t.id, on: true }, trn('{name} is off {n} files.', menu.t.n, { name: menu.t.name })) },
      ]} />}
      {rename && <Dialog title={tr('Rename {name}', { name: rename.name })} onClose={() => setRename(null)}><form onSubmit={(e) => { e.preventDefault(); saveName(name); }}>
        <TagBox className="hz-input" list={used.filter((t) => t.id !== rename.id)} value={name} onChange={setName} onPick={saveName} fresh autoFocus label={tr('New name')} placeholder={tr('New name')} />
        <p>{tr("Use another tag's name to merge the two.")}</p><div className="hz-row"><Button variant="primary" type="submit" disabled={!name.trim()}>{tr('Rename')}</Button></div></form></Dialog>}
      {again && <Dialog title={tr('Tag everything again?')} onClose={() => setAgain(false)}><form onSubmit={(e) => { e.preventDefault(); setAgain(false); run('tag_again', { items: null }, tr('Tagging everything again.')); }}>
        <p>{tr('Useful after an update brings a better tagger. It takes as long as the first time. Your tags stay until the new ones are in, and so do the tags you added, renamed or removed.')}</p>
        <div className="hz-row"><Button variant="primary" type="submit" autoFocus>{tr('Tag again')}</Button><Button onClick={() => setAgain(false)}>{tr('Cancel')}</Button></div></form></Dialog>}
      {clearing && <Dialog title={trn('Remove {n} Stash tags?', status?.stash ?? 0)} onClose={() => setClearing(false)}><form onSubmit={(e) => { e.preventDefault(); setClearing(false); run('clear_stash_tags', {}, tr('The old Stash tags are gone.')); }}>
        <p>{tr('They come off every file. Tags you add in Hizou and automatic ones stay, and so do plays, markers and everything else.')}</p>
        <div className="hz-row"><Button variant="danger" type="submit">{tr('Remove them')}</Button><Button autoFocus onClick={() => setClearing(false)}>{tr('Keep them')}</Button></div></form></Dialog>}
    </div>
  );
}
