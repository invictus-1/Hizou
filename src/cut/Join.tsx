// Joining videos into one, on the PC and the phone. They're put together as they are (cut.rs), if they
// match: clips from one camera do. Others have to be made again for it (make.rs).
import { invoke } from '@tauri-apps/api/core';
import { useEffect, useState } from 'react';
import { clock, coverUrl, label, type Library, type Row } from '../model';
import { Button, Icon, IconButton } from '../ui';
import type { Part } from './cut';
import { Colours, lostColours, stopped, type Lost } from './Tools';

export function Join({ lib, rows, phone, onClose, onSaving, say }: { lib: Library; rows: Row[]; phone?: boolean; onClose: () => void; onSaving: () => void; say: (t: unknown) => void }) {
  const [all, setAll] = useState(rows), [mute, setMute] = useState(false), [busy, setBusy] = useState(false);
  /** Null while it's being looked at. */
  const [parts, setParts] = useState<Part[] | null>(null), [why, setWhy] = useState('');
  const [again, setAgain] = useState(false), [colours, setColours] = useState<Lost | null>(null);
  useEffect(() => {
    let on = true;
    setParts(null); setWhy('');
    invoke<Part[]>('cut_fits', { ids: all.map((r) => r.id), mute }).then((p) => on && setParts(p), (e) => on && setWhy(String(e)));
    return () => { on = false; };
  }, [all, mute]);
  const move = (i: number, by: number) => { const n = [...all]; n.splice(i + by, 0, n.splice(i, 1)[0]); setAll(n); };
  const make = !!why && again && all.length <= 100;
  const save = async (plain = false) => {
    if (!(parts || make) || busy) return;
    setBusy(true);
    const wish = make ? { parts: all.map((r): Part => ({ file: r.id, from: 0, to: null })), turn: 0, mute, replace: false, make: { plain } } : { parts, turn: 0, mute, replace: false };
    try { await invoke('cut_save', { wish }); onSaving(); onClose(); } catch (e) { setBusy(false); const lost = make ? lostColours(e) : null; if (lost) setColours(lost); else if (!stopped(e)) say(e); }
  };
  return (
    <div className="hz-join">
      {colours && <Colours what={colours} phone={phone} onYes={() => { setColours(null); save(true); }} onNo={() => setColours(null)} />}
      <p>They become one new video, in this order, saved beside the first one. These videos stay as they are.</p>
      <ol>{all.map((r, i) => { const src = coverUrl(lib, r); return (
        <li key={r.id}>{src ? <img src={src} alt="" /> : <Icon name="film" />}<span>{label(r)}</span><em>{clock(r.dur)}</em>
          <IconButton icon="up" label={`Move ${label(r)} up`} disabled={i === 0 || busy} onClick={() => move(i, -1)} /><IconButton icon="downward" label={`Move ${label(r)} down`} disabled={i === all.length - 1 || busy} onClick={() => move(i, 1)} /></li>); })}</ol>
      <label className="hz-check"><input type="checkbox" checked={mute} onChange={(e) => setMute(e.target.checked)} />Without sound</label>
      {why ? <><p role="alert" className="hz-wrong">{why}</p><label className="hz-check"><input type="checkbox" checked={again} onChange={(e) => setAgain(e.target.checked)} />Make them again, so they fit</label>{again && <p className="hz-cut-note">That takes longer, and the quality is a little lower. They all get the first one's size, with black bars beside those of another shape.</p>}</> : <p className="hz-cut-note">{parts ? `Together ${clock(all.reduce((n, r) => n + r.dur, 0))}.` : 'Checking that they fit together…'}</p>}
      <div className="hz-row"><Button variant="primary" disabled={!(parts || make) || busy} onClick={() => save()}>{busy && make ? 'Getting ready…' : `Join ${all.length} videos`}</Button><Button variant="ghost" onClick={() => { if (!busy) onClose(); else if (make) invoke('cut_cancel').catch(() => {}); }}>Cancel</Button></div>
    </div>
  );
}
