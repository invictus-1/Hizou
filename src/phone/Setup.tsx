// The first time: letting Hizou read folders, showing it the one from the PC, and the password.
import { invoke } from '@tauri-apps/api/core';
import React, { useEffect, useState } from 'react';
import { Button, cx, Icon, IconButton } from '../ui';
import { useBack } from './back';

export type Start = { access: boolean; places: Array<{ path: string; name: string }>; patience: number; new: boolean; from: string | null; there: boolean };
type Folders = { path: string; up: string | null; vault: boolean; folders: Array<{ name: string; path: string; vault: boolean }> };
const last = (path: string) => path.split('/').filter(Boolean).pop() ?? path;

export function Setup({ start, again, done, cancel }: { start: Start; /** Asks Android again. */ again: () => void; done: () => void; /** There's a library already. */ cancel?: () => void }) {
  const [at, setAt] = useState<Folders | null>(null), [chosen, setChosen] = useState<string | null>(null), [note, setNote] = useState('');
  const look = (path: string) => invoke<Folders>('phone_folders', { path }).then((f) => { setNote(''); setAt(f); if (f.vault) setChosen(f.path); }, (e) => setNote(String(e)));
  const root = start.places.find((p) => at && (at.path === p.path || at.path.startsWith(p.path + '/')));
  const atRoot = !!root && at?.path === root.path, one = start.places.length === 1;
  const up = () => { if (!at?.up || atRoot) setAt(null); else look(at.up); };
  // Where back leads: out of the password, up a folder, to the list of storages, or out of here.
  const back = chosen ? () => { setChosen(null); if (at?.vault) up(); } : at && !(one && atRoot) ? up : cancel;
  useBack(back);
  // One storage only: no need to ask which.
  useEffect(() => { if (start.access && !at && one && !chosen) look(start.places[0].path); }, [start.access, at, chosen]);

  if (chosen) return <Password path={chosen} back={back!} done={done} />;
  if (!start.access) return (
    <div className="ph-setup"><div className="ph-setup-in">
      {cancel && <IconButton icon="back" label="Back" onClick={cancel} />}
      <i className="ph-sign" lang="ja">秘蔵</i><h1>Bring your library along</h1>
      <p>Hizou on the phone opens the encrypted backup that Hizou on your PC makes.</p>
      <ol><li>On the PC, turn on <b>Maximum security</b> in Hizou's settings, then choose <b>Back up the vault…</b></li><li>Copy that folder to this phone or its SD card, with a cable for example.</li><li>Show Hizou where it is.</li></ol>
      <p>For that, Android asks whether Hizou may manage all files. Hizou only reads the folder you choose, and never changes or deletes anything in it. It has no permission for the internet at all, so nothing can leave the phone.</p>
      <Button variant="primary" onClick={() => invoke('phone_allow').catch((e) => setNote(String(e)))}>Allow reading files</Button><Button onClick={again}>I've allowed it</Button><p role="alert" className="hz-wrong">{note}</p></div></div>
  );
  return (
    <div className="ph-setup"><header className="ph-bar">{back && <IconButton icon="back" label="Back" onClick={back} />}
      <b className={cx(!back && 'first')}>{at ? (atRoot ? root!.name : last(at.path)) : 'Where is it?'}</b></header>
      <p className="ph-lead">Choose the folder you copied from your PC. The ones Hizou can open have a gate in front of them.</p>
      {note && <p role="alert" className="hz-wrong ph-lead">{note}</p>}
      <div className="ph-folders">{at ? at.folders.map((f) => (
        <button key={f.path} type="button" className={cx(f.vault && 'vault')} onClick={() => (f.vault ? setChosen(f.path) : look(f.path))}><Icon name={f.vault ? 'gate' : 'folder'} /><span>{f.name}</span>{f.vault ? <em>Hizou vault</em> : <Icon name="next" size={16} />}</button>))
        : start.places.map((p) => <button key={p.path} type="button" onClick={() => look(p.path)}><Icon name="folder" /><span>{p.name}</span><Icon name="next" size={16} /></button>)}
        {at && !at.folders.length && <p className="ph-lead">There are no folders in here.</p>}</div></div>
  );
}

function Password({ path, back, done }: { path: string; back: () => void; done: () => void }) {
  const [password, setPassword] = useState(''), [busy, setBusy] = useState(false), [note, setNote] = useState('');
  const open = (e: React.FormEvent) => {
    e.preventDefault();
    if (!password || busy) return;
    setBusy(true); setNote('');
    invoke('phone_bring', { path, password }).then(done, (x) => { setNote(String(x)); setBusy(false); });
  };
  return (
    <div className="ph-setup"><form className="ph-setup-in" onSubmit={open}>
      <IconButton icon="back" label="Back" onClick={back} disabled={busy} /><i className="ph-sign" lang="ja">開</i><h1>Open {last(path)}</h1>
      <p>Use the password from your PC, or the recovery key. From now on it opens the gates on this phone too.</p>
      <input className="hz-input" type="password" autoComplete="off" aria-label="Password" placeholder="Password" value={password} onChange={(e) => { setPassword(e.target.value); setNote(''); }} />
      <Button variant="primary" type="submit" disabled={busy || !password}>{busy ? 'Opening…' : 'Open it'}</Button><p role="alert" className="hz-wrong">{note}</p></form></div>
  );
}
