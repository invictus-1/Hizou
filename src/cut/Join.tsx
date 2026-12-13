// Joining videos into one, on the PC and the phone. They're put together as they are (cut.rs), so they have
// to match: clips from one camera do.
import { invoke } from '@tauri-apps/api/core';
import { useEffect, useState } from 'react';
import { clock, coverUrl, label, type Library, type Row } from '../model';
import { Button, Icon, IconButton } from '../ui';
import type { Part } from './cut';

export function Join({ lib, rows, onClose, onSaving, say }: { lib: Library; rows: Row[]; onClose: () => void; onSaving: () => void; say: (t: unknown) => void }) {
  const [all, setAll] = useState(rows), [mute, setMute] = useState(false), [busy, setBusy] = useState(false);
  /** Null while it's being looked at. */
  const [parts, setParts] = useState<Part[] | null>(null), [why, setWhy] = useState('');
  useEffect(() => {
    let on = true;
    setParts(null); setWhy('');
    invoke<Part[]>('cut_fits', { ids: all.map((r) => r.id), mute }).then((p) => on && setParts(p), (e) => on && setWhy(String(e)));
    return () => { on = false; };
  }, [all, mute]);
  const move = (i: number, by: number) => { const n = [...all]; n.splice(i + by, 0, n.splice(i, 1)[0]); setAll(n); };
  const save = async () => {
    if (!parts || busy) return;
    setBusy(true);
    try { await invoke('cut_save', { wish: { parts, turn: 0, mute, replace: false } }); onSaving(); onClose(); } catch (e) { say(e); setBusy(false); }
  };
  return (
    <div className="hz-join">
      <p>They become one new video, in this order, saved beside the first one. These videos stay as they are.</p>
      <ol>{all.map((r, i) => { const src = coverUrl(lib, r); return (
        <li key={r.id}>{src ? <img src={src} alt="" /> : <Icon name="film" />}<span>{label(r)}</span><em>{clock(r.dur)}</em>
          <IconButton icon="up" label={`Move ${label(r)} up`} disabled={i === 0 || busy} onClick={() => move(i, -1)} /><IconButton icon="downward" label={`Move ${label(r)} down`} disabled={i === all.length - 1 || busy} onClick={() => move(i, 1)} /></li>); })}</ol>
      <label className="hz-check"><input type="checkbox" checked={mute} onChange={(e) => setMute(e.target.checked)} />Without sound</label>
      {why ? <p role="alert" className="hz-wrong">{why}</p> : <p className="hz-cut-note">{parts ? `Together ${clock(all.reduce((n, r) => n + r.dur, 0))}.` : 'Checking that they fit together…'}</p>}
      <div className="hz-row"><Button variant="primary" disabled={!parts || busy} onClick={save}>Join {all.length} videos</Button><Button variant="ghost" onClick={onClose}>Cancel</Button></div>
    </div>
  );
}
