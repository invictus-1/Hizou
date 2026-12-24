// Choosing which of the phone's own folders are in Hizou.
import { invoke } from '@tauri-apps/api/core';
import { useEffect, useState } from 'react';
import { Button, cx, Icon, IconButton } from '../ui';
import { useBack } from './back';
import { last, useFolders, type Start } from './Setup';
import { said, tr, trn } from '../words';

export type OwnFolder = { id: number; path: string; there: boolean; guard: number; files: number; bytes: number; sealed: number; originals: number; /** Encrypted files that aren't in their folder any more, with no original either. */ lost: number };
export type Own = { folders: OwnFolder[]; usual: string[] };
export const getOwn = () => invoke<Own>('phone_own');
const SAYS: Record<string, string> = { DCIM: tr('What the camera takes'), Pictures: tr('Screenshots and saved pictures'), Movies: tr('Saved videos'), Download: tr('What you downloaded') };

export function AddFolders({ start, done, cancel }: { start: Start; done: () => void; cancel?: () => void }) {
  const [own, setOwn] = useState<Own | null>(null), [on, setOn] = useState<string[]>([]), [more, setMore] = useState<string[]>([]);
  const [finding, setFinding] = useState(false), [busy, setBusy] = useState(false), [note, setNote] = useState('');
  useEffect(() => { getOwn().then((o) => { setOwn(o); if (!o.folders.length) setOn(o.usual.filter((p) => last(p) === 'DCIM')); }, (e) => setNote(said(e))); }, []);
  useBack(!finding && !busy && cancel);
  const all = [...(own?.usual ?? []), ...more];
  const turn = (p: string) => setOn(on.includes(p) ? on.filter((x) => x !== p) : [...on, p]);
  const add = () => { setBusy(true); setNote(''); invoke('phone_add', { paths: on }).then(done, (e) => { setNote(said(e)); setBusy(false); }); };
  if (finding) return <Find start={start} back={() => setFinding(false)} take={(p) => { if (!all.includes(p)) setMore([...more, p]); if (!on.includes(p)) setOn([...on, p]); setFinding(false); }} />;
  return (
    <div className="ph-setup"><header className="ph-bar">{cancel && <IconButton icon="back" label={tr('Back')} onClick={cancel} disabled={busy} />}<b className={cx(!cancel && 'first')}>{tr('Which folders?')}</b></header>
      <p className="ph-lead">{tr("Hizou shows what's in them and keeps up with what's new. Your files stay where they are, and nothing about them changes.")}</p>
      <div className="ph-folders">{all.map((p) => { const name = last(p), card = !p.startsWith('/storage/emulated/'); return (
        <button key={p} type="button" role="checkbox" aria-checked={on.includes(p)} className={cx('pick', on.includes(p) && 'on')} onClick={() => turn(p)}><Icon name="folder" /><span>{name}{card && ' (SD card)'}<em>{own?.usual.includes(p) ? SAYS[name] : p.replace(/^\/storage\/(emulated\/\d+|[^/]+)\//, '')}</em></span><i>{on.includes(p) && <Icon name="check" size={16} />}</i></button>); })}
        <button type="button" onClick={() => setFinding(true)}><Icon name="plus" /><span>{tr('Another folder…')}</span></button></div>
      <div className="ph-foot">{note && <p role="alert" className="hz-wrong">{note}</p>}<Button variant="primary" disabled={!on.length || busy} onClick={add}>{busy ? tr('Adding…') : on.length > 1 ? trn('Add {n} folders', on.length) : tr('Add this folder')}</Button></div></div>
  );
}

function Find({ start, back, take }: { start: Start; back: () => void; take: (path: string) => void }) {
  const { at, atRoot, look, up, note, title } = useFolders(start);
  const out = at && !(start.places.length === 1 && atRoot) ? up : back;
  useBack(out);
  return (
    <div className="ph-setup"><header className="ph-bar"><IconButton icon="back" label={tr('Back')} onClick={out} /><b>{title}</b></header>
      {note && <p role="alert" className="hz-wrong ph-lead">{note}</p>}
      <div className="ph-folders">{at ? at.folders.map((f) => <button key={f.path} type="button" disabled={f.vault} onClick={() => look(f.path)}><Icon name={f.vault ? 'gate' : 'folder'} /><span>{f.name}</span>{f.vault ? <em>{tr('Hizou vault')}</em> : <Icon name="next" size={16} />}</button>)
        : start.places.map((p) => <button key={p.path} type="button" onClick={() => look(p.path)}><Icon name="folder" /><span>{p.name}</span><Icon name="next" size={16} /></button>)}
        {at && !at.folders.length && <p className="ph-lead">{tr('There are no more folders in here.')}</p>}</div>
      {at && !atRoot && <div className="ph-foot"><Button variant="primary" onClick={() => take(at.path)}>{tr('Choose {name}', { name: title })}</Button></div>}</div>
  );
}
