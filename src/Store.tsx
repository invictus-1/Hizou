// The vault's own folders, for files that were moved into it one by one (src-tauri/src/safe.rs does the
// work). The same on the PC and the phone: there the questions come up from the bottom.
import { invoke } from '@tauri-apps/api/core';
import { useEffect, useState } from 'react';
import type { Frame } from './Bin';
import { many, vaultTop, type Folder, type Library, type Row } from './model';
import type { Say } from './Panels';
import { Button, cx, Icon, IconButton, type IconName, type MenuItem } from './ui';

/** Files that are in one of these folders, and can be moved. What came from the PC is only read on the phone. */
export const stored = (lib: Library, r: Row) => lib.folders.get(r.folder)?.safe === 1;
/** The folder something was put in last. */
let lately: number | null = null;

type All = { lib: Library; phone?: boolean; Frame: Frame; say: Say; /** Loads the library again. */ reload: () => Promise<unknown>; onClose: () => void };

/** Walking through the vault's folders, with a way to make one. */
function Folders({ lib, at, go, not, reload }: { lib: Library; at: number | null; go: (id: number | null) => void; /** A folder that's on its way itself. */ not?: number; reload: () => Promise<unknown> }) {
  const [name, setName] = useState<string | null>(null), [wrong, setWrong] = useState(''), [busy, setBusy] = useState(false);
  const top = vaultTop(lib), here = at == null ? top : lib.folders.get(at), kids = (here?.kids ?? []).filter((k) => k.id !== not && k.safe === 1);
  const make = () => {
    if (!name?.trim() || busy) return;
    setBusy(true); setWrong('');
    invoke<number>('safe_make', { up: here?.id ?? null, name }).then(async (id) => { await reload(); setName(null); go(id); }, (e) => setWrong(String(e))).finally(() => setBusy(false));
  };
  return (
    <div className="st-folders">
      <div className="st-at">{here && here !== top && <IconButton icon="back" label="Up one folder" onClick={() => go(here.parent === top?.id ? null : here.parent)} />}<Icon name={here && here !== top ? 'folder' : 'lock'} /><b>{here?.name ?? 'Vault'}</b>
        {name == null && <Button variant="ghost" icon="plus" onClick={() => setName('')}>New folder</Button>}</div>
      {name != null && <div className="st-new"><input className="hz-input" autoFocus value={name} maxLength={120} placeholder="Name of the new folder" aria-label="Name of the new folder" onChange={(e) => { setName(e.target.value); setWrong(''); }}
        onKeyDown={(e) => { if (e.key === 'Enter') { e.preventDefault(); make(); } if (e.key === 'Escape') { e.stopPropagation(); setName(null); setWrong(''); } }} /><Button disabled={busy || !name.trim()} onClick={make}>Make it</Button></div>}
      {wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
      <div className="st-list">{kids.map((k) => <button key={k.id} type="button" onClick={() => go(k.id)}><Icon name={k.hidden ? 'lock' : 'folder'} /><b>{k.name}</b><span>{many(k.videos + k.images, 'file')}</span><Icon name="next" size={14} /></button>)}
        {!kids.length && <p>{here && here !== top ? 'There are no folders in this one.' : 'There are no folders in the vault yet.'}</p>}</div></div>
  );
}

function Ways<T extends string>({ label, list, on, set }: { label: string; list: Array<[T, string, string]>; on: T; set: (v: T) => void }) {
  return <div className="st-ways" role="radiogroup" aria-label={label}>{list.map(([id, name, text]) => <button key={id} type="button" role="radio" aria-checked={on === id} className={cx(on === id && 'on')} onClick={() => set(id)}><span><b>{name}</b>{text}</span><i /></button>)}</div>;
}

/** Into the vault, or from one of its folders to another. */
export function Into({ lib, rows, phone, bin, Frame, reload, onClose, after, out }: Omit<All, 'say'> & { rows: Row[]; /** On the phone: Android has a bin. */ bin?: boolean; after: () => void; /** The other way. */ out: () => void }) {
  const known = lately != null && lib.folders.get(lately)?.safe === 1 ? lately : null;
  const all = rows.every((r) => stored(lib, r)), from = new Set(rows.map((r) => r.folder));
  const [at, setAt] = useState<number | null>(all || from.has(known!) ? null : known), [way, setWay] = useState<'move' | 'keep' | 'good'>('move'), [password, setPassword] = useState(''), [wrong, setWrong] = useState(''), [busy, setBusy] = useState(false);
  // Only Hizou has some of them already. There's nothing to choose for those.
  const plain = rows.filter((r) => r.sealed !== 2), one = rows.length === 1, it = one ? 'it' : 'them', n = one ? 'this file' : many(rows.length, 'file');
  const here = at ?? vaultTop(lib)?.id, same = all && from.size === 1 && here != null && from.has(here);
  const go = (close: () => void) => {
    if (busy || same) return;
    setBusy(true); setWrong('');
    lately = at;
    invoke('safe_in', { files: rows.map((r) => r.id), to: at, keep: plain.length > 0 && way === 'keep', forGood: plain.length > 0 && way === 'good', password: way === 'good' ? password : null }).then(() => { after(); close(); }, (e) => { setWrong(String(e)); setBusy(false); });
  };
  return (
    <Frame title={all ? `Move ${n} to` : `${one ? 'This file' : many(rows.length, 'file')} into the vault`} onClose={onClose}>{(close) => <form className="st" onSubmit={(e) => { e.preventDefault(); go(close); }}>
      <Folders {...{ lib, at, reload }} go={setAt} />
      {plain.length > 0 && <>
        <Ways label="What happens to the originals" on={way} set={(w) => { setWay(w); setWrong(''); }} list={[
          ['move', 'Move', phone ? (bin ? `The ${one ? 'original goes' : 'originals go'} to Android's bin for 30 days. ${one ? 'It' : 'They'} can still be opened there.` : `Hizou keeps the ${one ? 'original' : 'originals'} in its bin for 30 days.`) : `The ${one ? 'original goes' : 'originals go'} to the Recycle Bin. ${one ? 'It' : 'They'} can still be opened there until you empty it.`],
          ['keep', 'Copy', `The ${one ? 'original stays' : 'originals stay'} where ${one ? 'it is' : 'they are'}.`],
          ['good', `Move, and delete the ${one ? 'original' : 'originals'} for good`, "That can't be undone."]]} />
        <p>Each file is encrypted, read back and compared with its original before anything happens to that.</p>
        {way !== 'keep' && phone && <p><b>Do you use Google Photos, OneDrive or Samsung Cloud?</b> They may have their own {one ? 'copy' : 'copies'}, which Hizou can't see. Removing a photo here can also remove it there.</p>}
        {way !== 'keep' && <p><b>The encrypted {one ? 'copy is the only one' : 'copies are the only ones'} after this.</b> Copy the vault's folder to another place now and then.</p>}
        {way === 'good' && <input className="hz-input" type="password" autoComplete="off" placeholder="Your password" aria-label="Your password" value={password} onChange={(e) => { setPassword(e.target.value); setWrong(''); }} />}</>}
      {wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
      <div className="hz-row"><Button variant={way === 'good' && plain.length ? 'danger' : 'primary'} type="submit" disabled={busy || same || (way === 'good' && plain.length > 0 && !password)}>{same ? (one ? "It's in here already" : "They're in here already") : plain.length && way === 'keep' ? `Copy ${it} here` : `Move ${it} here`}</Button>
        {all && <Button disabled={busy} onClick={() => { out(); close(); }}>Take {it} out of the vault…</Button>}<Button variant="ghost" onClick={close}>Cancel</Button></div></form>}</Frame>
  );
}

/** Out of the vault, as ordinary files again. */
export function Out({ lib, rows, phone, Frame, say, onClose, after }: Omit<All, 'reload'> & { rows: Row[]; after: () => void }) {
  /** null: back to where they were. Another folder is '' until one is picked. */
  const [to, setTo] = useState<string | null>(null), [folders, setFolders] = useState<string[]>([]), [wrong, setWrong] = useState(''), [busy, setBusy] = useState(false), [q, setQ] = useState('');
  const one = rows.length === 1;
  useEffect(() => {
    invoke<{ roots: Array<{ id: number; guard: number }> }>('vault_status').then((s) => {
      // Not where everything is only kept in Hizou.
      const shut = new Set(s.roots.filter((r) => r.guard === 2).map((r) => r.id));
      setFolders([...lib.folders.values()].filter((f) => !f.safe && !shut.has(f.root) && (!phone || f.root > 2 ** 40)).map((f) => f.path).sort((a, b) => a.localeCompare(b)));
    }, say);
  }, []);
  const words = q.toLowerCase().split(/\s+/).filter(Boolean), found = folders.filter((f) => words.every((w) => f.toLowerCase().includes(w))).slice(0, 200);
  // Only into a folder that can be seen here with its check mark.
  const sure = to == null || found.includes(to);
  const go = (close: () => void) => { if (busy || !sure) return; setBusy(true); setWrong(''); invoke('safe_out', { files: rows.map((r) => r.id), to }).then(() => { after(); close(); }, (e) => { setWrong(String(e)); setBusy(false); }); };
  const name = (p: string) => p.split(/[\\/]/).filter(Boolean).pop() ?? p;
  return (
    <Frame title={one ? 'Take this file out?' : `Take ${many(rows.length, 'file')} out?`} onClose={onClose}>{(close) => <form className="st" onSubmit={(e) => { e.preventDefault(); go(close); }}>
      <p>{one ? 'It becomes an ordinary file' : 'They become ordinary files'} again, which anyone who has this {phone ? 'phone' : 'PC'} can open. The encrypted copy only goes once the file is written and was read back.</p>
      <Ways label="Where to" on={to == null ? 'back' : 'other'} set={(w) => setTo(w === 'back' ? null : folders.length === 1 ? folders[0] : '')} list={[['back', one ? 'Back to where it was' : 'Back to where they were', one ? 'The folder it came from.' : 'The folder each one came from.'], ...(folders.length ? [['other', 'Another folder', 'One that Hizou shows.'] as ['other', string, string]] : [])]} />
      {to != null && <>{folders.length > 8 && <input className="hz-input" value={q} spellCheck={false} placeholder="Find a folder" aria-label="Find a folder" onChange={(e) => setQ(e.target.value)} />}
        <div className="st-list" role="radiogroup" aria-label="Folder">{found.map((f) => <button key={f} type="button" role="radio" aria-checked={to === f} className={cx(to === f && 'on')} title={f} onClick={() => setTo(f)}><Icon name="folder" /><b>{name(f)}</b><span>{f.replace(/^\/storage\/(emulated\/\d+|[^/]+)\//, '')}</span>{to === f && <Icon name="check" size={16} />}</button>)}</div></>}
      {wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
      <div className="hz-row"><Button variant="primary" type="submit" disabled={busy || !sure}>{sure ? `Take ${one ? 'it' : 'them'} out` : 'Pick a folder'}</Button><Button variant="ghost" onClick={close}>{one ? 'Keep it' : 'Keep them'} in the vault</Button></div></form>}</Frame>
  );
}

/** What's being asked about one folder, or about the name of a file. */
export type Asked = { what: 'new' | 'name' | 'move'; folder: Folder } | { what: 'file'; row: Row };
export function AskFolder({ asked, lib, Frame, reload, onClose }: Omit<All, 'phone' | 'say'> & { asked: Asked }) {
  const was = asked.what === 'file' ? asked.row.name.replace(/\.[^.]+$/, '') : asked.what === 'name' ? asked.folder.name : '';
  const [name, setName] = useState(was), [at, setAt] = useState<number | null>(null), [busy, setBusy] = useState(false), [wrong, setWrong] = useState('');
  const run = (cmd: string, args: object, close: () => void) => { if (busy) return; setBusy(true); setWrong(''); invoke(cmd, args as any).then(async () => { await reload(); close(); }, (e) => { setWrong(String(e)); setBusy(false); }); };
  if (asked.what === 'move') {
    const f = asked.folder, to = at ?? vaultTop(lib)!.id;
    return <Frame title={`Move ${f.name} to`} onClose={onClose}>{(close) => <form className="st" onSubmit={(e) => { e.preventDefault(); run('safe_change', { id: f.id, name: null, into: to }, close); }}>
      <Folders {...{ lib, at, reload }} go={setAt} not={f.id} />{wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
      <div className="hz-row"><Button variant="primary" type="submit" disabled={busy || f.parent === to}>{f.parent === to ? "It's in here already" : 'Move it here'}</Button><Button variant="ghost" onClick={close}>Cancel</Button></div></form>}</Frame>;
  }
  const send = (close: () => void) => asked.what === 'file' ? run('safe_rename', { file: asked.row.id, name }, close) : asked.what === 'new' ? run('safe_make', { up: asked.folder.id, name }, close) : run('safe_change', { id: asked.folder.id, name, into: null }, close);
  return <Frame title={asked.what === 'new' ? 'New folder' : 'Rename'} onClose={onClose}>{(close) => <form className="st" onSubmit={(e) => { e.preventDefault(); if (name.trim() && name !== was) send(close); }}>
    <input className="hz-input" autoFocus value={name} maxLength={120} placeholder="Name" aria-label="Name" onFocus={(e) => e.target.select()} onChange={(e) => { setName(e.target.value); setWrong(''); }} />{wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
    <div className="hz-row"><Button variant="primary" type="submit" disabled={busy || !name.trim() || name === was}>{asked.what === 'new' ? 'Make it' : 'Rename'}</Button><Button variant="ghost" onClick={close}>Cancel</Button></div></form>}</Frame>;
}

/** What can be done with one of these folders, for a menu. */
export function folderActs(lib: Library, f: Folder, ask: (a: Asked) => void, reload: () => Promise<unknown>, say: Say, /** After the folder itself is gone. */ gone: () => void, /** There's no PIN yet. */ pin: () => void): MenuItem[] {
  if (f.safe !== 1) return [];
  const item = (icon: IconName, label: string, run: () => void): MenuItem => ({ icon, label, run });
  const hide = (on: boolean) => invoke('safe_hide', { id: f.id, on }).then(async () => { await reload(); say(on ? `${f.name} only shows with your PIN now.` : `${f.name} shows without the PIN again.`); }, say);
  const made = item('plus', 'New folder in here…', () => ask({ what: 'new', folder: f }));
  if (f.parent == null) return [made];
  return [made, item('pen', 'Rename…', () => ask({ what: 'name', folder: f })), item('folder', 'Move to another folder…', () => ask({ what: 'move', folder: f })),
    ...(f.hidden === 2 ? [] : [f.hidden ? item('lock', 'Show it without the PIN', () => hide(false)) : item('lock', 'Hide it until the PIN is typed', () => (lib.hasPin ? hide(true) : pin()))]),
    item('trash', 'Delete this folder', () => invoke('safe_remove', { id: f.id }).then(async () => { gone(); await reload(); say(`${f.name} is gone.`); }, say))];
}
