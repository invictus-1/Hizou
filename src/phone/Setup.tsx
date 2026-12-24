// The first time: letting Hizou read folders, and what goes into it: the phone's own photos and
// videos, the library from the PC, or both.
import { invoke } from '@tauri-apps/api/core';
import React, { useEffect, useState } from 'react';
import { Button, cx, Icon, IconButton } from '../ui';
import { useBack } from './back';
import { AddFolders } from './Own';
import { trx } from '../rich';
import { said, tr } from '../words';

export type Start = { access: boolean; places: Array<{ path: string; name: string; free: number | null }>; patience: number; new: boolean; from: string | null; there: boolean; /** The phone has folders of its own in the library. */ own: boolean; /** Encrypted files from before Hizou was uninstalled. */ left: string | null; /** Android keeps what's deleted for a while. */ bin: boolean; /** Screenshots and recordings are allowed. */ shots?: boolean; /** The library was damaged when Hizou started, and what came of it. */ said?: string | null };
type Folders = { path: string; up: string | null; vault: boolean; folders: Array<{ name: string; path: string; vault: boolean }> };
export const last = (path: string) => path.split('/').filter(Boolean).pop() ?? path;
export type What = 'own' | 'pc' | 'left';

/** Walking through the phone's folders. */
export function useFolders(start: Start, found?: (f: Folders) => void) {
  const [at, setAt] = useState<Folders | null>(null), [note, setNote] = useState(''), one = start.places.length === 1;
  const look = (path: string) => invoke<Folders>('phone_folders', { path }).then((f) => { setNote(''); setAt(f); found?.(f); }, (e) => setNote(said(e)));
  const root = start.places.find((p) => at && (at.path === p.path || at.path.startsWith(p.path + '/'))), atRoot = !!root && at?.path === root.path;
  const up = () => { if (!at?.up || atRoot) setAt(null); else look(at.up); };
  // One storage only: no need to ask which.
  useEffect(() => { if (start.access && !at && one) look(start.places[0].path); }, [start.access, at]);
  return { at, atRoot, look, up, note, title: at ? (atRoot ? root!.name : last(at.path)) : tr('Where is it?') };
}

export function Setup({ start, want, again, done, cancel }: { start: Start; /** Asked for in the settings. */ want?: What; /** Asks Android again. */ again: () => void; done: (what: What) => void; /** There's a library already. */ cancel?: () => void }) {
  const [what, setWhat] = useState<What | undefined>(want), [note, setNote] = useState('');
  const back = what && !want ? () => setWhat(undefined) : cancel;
  useBack(!(start.access && what) && back);
  if (!start.access) return (
    <div className="ph-setup"><div className="ph-setup-in">
      {cancel && <IconButton icon="back" label={tr('Back')} onClick={cancel} />}
      <i className="ph-sign" lang="ja">秘蔵</i><h1>{tr('A storehouse on your phone')}</h1>
      <p>{tr('Hizou keeps the photos and videos on this phone in one place, and opens the encrypted library from your PC.')}</p>
      <p>{tr('For that, Android asks whether Hizou may manage all files. Hizou only looks in the folders you choose, and leaves your files as they are unless you ask for something else. It has no permission for the internet at all, so nothing can leave the phone.')}</p>
      <Button variant="primary" onClick={() => invoke('phone_allow').catch((e) => setNote(said(e)))}>{tr('Allow reading files')}</Button><Button onClick={again}>{tr("I've allowed it")}</Button><p role="alert" className="hz-wrong">{note}</p></div></div>
  );
  if (what === 'own') return <AddFolders start={start} cancel={back} done={() => done('own')} />;
  if (what === 'left') return <Password path={start.left!} own back={back!} done={() => done('left')} />;
  if (what === 'pc') return <FromPC start={start} cancel={back} done={() => done('pc')} />;
  return (
    <div className="ph-setup"><div className="ph-setup-in"><i className="ph-sign" lang="ja">秘蔵</i><h1>{tr('What goes in first?')}</h1><p>{tr('You can add the other one later, in the settings.')}</p>
      {start.left && <button type="button" className="ph-big" onClick={() => setWhat('left')}><Icon name="lock" /><span><b>{tr('Encrypted files from before')}</b>{tr('An earlier Hizou on this phone left them. Your password opens them again')}</span><Icon name="next" size={18} /></button>}
      <button type="button" className="ph-big" onClick={() => setWhat('own')}><Icon name="image" /><span><b>{tr('Photos and videos on this phone')}</b>{tr('Choose which folders to show')}</span><Icon name="next" size={18} /></button>
      <button type="button" className="ph-big" onClick={() => setWhat('pc')}><Icon name="gate" /><span><b>{tr('My library from the PC')}</b>{tr('An encrypted copy you put on this phone')}</span><Icon name="next" size={18} /></button></div></div>
  );
}

function FromPC({ start, done, cancel }: { start: Start; done: () => void; cancel?: () => void }) {
  const [chosen, setChosen] = useState<string | null>(null), [help, setHelp] = useState(false);
  const { at, atRoot, look, up, note, title } = useFolders(start, (f) => { if (f.vault) setChosen(f.path); });
  // Where back leads: out of the password, up a folder, to the list of storages, or out of here.
  const back = help ? () => setHelp(false) : chosen ? () => { setChosen(null); if (at?.vault) up(); } : at && !(start.places.length === 1 && atRoot) ? up : cancel;
  useBack(back);
  if (chosen) return <Password path={chosen} back={back!} done={done} />;
  if (help) return (
    <div className="ph-setup"><div className="ph-setup-in"><IconButton icon="back" label={tr('Back')} onClick={back} /><h1>{tr('Getting it onto the phone')}</h1>
      <ol><li>{trx("On the PC, turn on {security} in Hizou's settings, then choose {backup}", { security: <b>{tr('Maximum security')}</b>, backup: <b>{tr('Back up the vault…')}</b> })}</li><li>{tr('Copy that folder to this phone or its SD card, with a cable for example.')}</li><li>{tr('Come back here and choose it.')}</li></ol>
      <p>{tr('Hizou only ever reads that folder, and never changes or deletes anything in it.')}</p></div></div>
  );
  return (
    <div className="ph-setup"><header className="ph-bar">{back && <IconButton icon="back" label={tr('Back')} onClick={back} />}<b className={cx(!back && 'first')}>{title}</b><IconButton icon="info" label={tr('How to get it here')} onClick={() => setHelp(true)} /></header>
      <p className="ph-lead">{tr('Choose the folder you copied from your PC. The ones Hizou can open have a gate in front of them.')}</p>
      {note && <p role="alert" className="hz-wrong ph-lead">{note}</p>}
      <div className="ph-folders">{at ? at.folders.map((f) => (
        <button key={f.path} type="button" className={cx(f.vault && 'vault')} onClick={() => (f.vault ? setChosen(f.path) : look(f.path))}><Icon name={f.vault ? 'gate' : 'folder'} /><span>{f.name}</span>{f.vault ? <em>{tr('Hizou vault')}</em> : <Icon name="next" size={16} />}</button>))
        : start.places.map((p) => <button key={p.path} type="button" onClick={() => look(p.path)}><Icon name="folder" /><span>{p.name}</span><Icon name="next" size={16} /></button>)}
        {at && !at.folders.length && <p className="ph-lead">{tr('There are no folders in here.')}</p>}</div></div>
  );
}

function Password({ path, own, back, done }: { path: string; /** This phone's, not from a PC. */ own?: boolean; back: () => void; done: () => void }) {
  const [password, setPassword] = useState(''), [busy, setBusy] = useState(false), [note, setNote] = useState('');
  const open = (e: React.FormEvent) => {
    e.preventDefault();
    if (!password || busy) return;
    setBusy(true); setNote('');
    invoke('phone_bring', { path, password }).then(done, (x) => { setNote(said(x)); setBusy(false); });
  };
  return (
    <div className="ph-setup"><form className="ph-setup-in" onSubmit={open}>
      <IconButton icon="back" label={tr('Back')} onClick={back} disabled={busy} /><i className="ph-sign" lang="ja">開</i><h1>{tr('Open {name}', { name: last(path) })}</h1>
      <p>{own ? tr('Use the password you had here, or the recovery key.') : tr('Use the password from your PC, or the recovery key. From now on it opens the gates on this phone too.')}</p>
      <input className="hz-input" type="password" autoComplete="off" aria-label={tr('Password')} placeholder={tr('Password')} value={password} onChange={(e) => { setPassword(e.target.value); setNote(''); }} />
      <Button variant="primary" type="submit" disabled={busy || !password}>{busy ? tr('Opening…') : tr('Open it')}</Button><p role="alert" className="hz-wrong">{note}</p></form></div>
  );
}
