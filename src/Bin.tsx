// The Bin, the same on the PC and the phone: what was deleted or replaced and can still come back. The
// backend decides what's in it and checks every key again (trash.rs); this only shows it.
import { invoke } from '@tauri-apps/api/core';
import { useEffect, useMemo, useRef, useState } from 'react';
import { bytes, dateTime, many, mediaUrl, shownPath } from './model';
import type { Say } from './Panels';
import { Button, cx, Icon } from './ui';

export type Binned = { key: string; file: number; item: number; name: string; place: string; video: boolean; older: boolean; here: boolean; at: number; until: number; size: number; cover: boolean; android: boolean; /** It was in the bin of an older library that was put back, so it doesn't go by itself. */ stays?: boolean };
type Done = { done: number; failed: number; why: string | null; only: number; sealed?: number };
/** How the PC and the phone each show a question or one file. */
export type Frame = (p: { title: string; onClose: () => void; children: (close: () => void) => React.ReactNode }) => React.ReactNode;

const DAY = 864e5;
export const left = (b: Binned) => { if (b.stays) return 'Stays here'; const d = Math.ceil((b.until - Date.now()) / DAY); return d <= 1 ? 'Last day' : `${d} days left`; };

// A few pictures at a time, so that a big bin doesn't ask for hundreds at once.
let busy = 0;
const queue: Array<() => void> = [];
async function picture(key: string, longest: number, wanted: () => boolean) {
  if (busy >= 3) await new Promise<void>((r) => queue.push(r));
  busy++;
  try { return wanted() ? URL.createObjectURL(new Blob([await invoke<ArrayBuffer>('bin_picture', { key, longest })], { type: 'image/jpeg' })) : null; } finally { busy--; queue.shift()?.(); }
}

/** One thing in the bin: the library's cover if that still shows it, or else the picture itself. */
function Pic({ b, longest }: { b: Binned; longest: number }) {
  const [url, setUrl] = useState(''), [bad, setBad] = useState(false), box = useRef<HTMLDivElement>(null), big = longest > 800;
  const cover = b.cover && (!big || b.video) && !bad;
  useEffect(() => {
    if (cover || b.video) return;
    let on = true, made = '';
    const see = new IntersectionObserver((e) => {
      if (!e.some((x) => x.isIntersecting)) return;
      see.disconnect();
      picture(b.key, longest, () => on).then((u) => { if (!u) return; if (!on) return URL.revokeObjectURL(u); made = u; setUrl(u); }, () => {});
    }, { rootMargin: '300px' });
    see.observe(box.current!);
    return () => { on = false; see.disconnect(); if (made) URL.revokeObjectURL(made); };
  }, [b.key, cover]);
  const src = cover ? mediaUrl(`cover/${b.item}.jpg?bin`) : url;
  return <div ref={box} className={cx('hz-bin-pic', big && 'big')}>{src ? <img src={src} alt="" draggable={false} onError={() => setBad(true)} /> : <Icon name={b.video ? 'film' : 'image'} size={28} />}</div>;
}

export function Bin({ phone, has, Frame, say, changed, title, locked }: {
  phone?: boolean; /** Android's own bin. Without it Hizou keeps ordinary files itself. */ has?: boolean; Frame: Frame; say: Say;
  /** Something came back, so the library has to be read again. */ changed: () => void;
  /** The bar at the top, with what's picked in it. */ title: (picked: number, clear: () => void) => React.ReactNode; locked?: boolean;
}) {
  const [all, setAll] = useState<Binned[] | null>(null), [away, setAway] = useState(0), [on, setOn] = useState<ReadonlySet<string>>(new Set());
  const [open, setOpen] = useState<Binned | null>(null), [ask, setAsk] = useState<{ list: Binned[]; what: string } | null>(null), [work, setWork] = useState(false), [most, setMost] = useState(120);
  const load = () => invoke<{ all: Binned[]; away: number }>('bin_list').then((b) => { setAll(b.all); setAway(b.away); setOn((o) => new Set(b.all.filter((x) => o.has(x.key)).map((x) => x.key))); }, (e) => { say(e); setAll((a) => a ?? []); });
  useEffect(() => { load(); }, [locked]);
  const picked = useMemo(() => all?.filter((b) => on.has(b.key)) ?? [], [all, on]);
  const deleted = useMemo(() => all?.filter((b) => !b.older) ?? [], [all]), older = useMemo(() => all?.filter((b) => b.older) ?? [], [all]);
  const toggle = (b: Binned) => setOn((o) => { const n = new Set(o); if (!n.delete(b.key)) n.add(b.key); return n; });

  const run = (cmd: 'bin_restore' | 'bin_delete', list: Binned[], close?: () => void) => {
    if (work || !list.length) return;
    setWork(true);
    invoke<Done>(cmd, { keys: list.map((b) => b.key) }).then((d) => {
      const back = cmd === 'bin_restore', one = list.length === 1 && d.done === 1;
      const what = one ? (back ? (list[0].older && list[0].here ? (list[0].video ? `The earlier ${list[0].name} is back, beside the newer one.` : 'Brought back. The one it replaced is kept for 30 days.') : `${list[0].name} is back.`) : `${list[0].name} is gone from ${phone ? 'the bin' : 'Hizou'} for good.`)
        : d.done ? `${many(d.done, 'file')} ${back ? (d.done === 1 ? 'is back' : 'are back') : 'deleted for good'}.` : '';
      const only = d.only ? (phone ? ` ${many(d.only, 'file')} ${d.only === 1 ? 'is' : 'are'} only in Hizou now.` : ` ${d.only === 1 && one ? 'Its original is' : 'The originals are'} still in the Windows Recycle Bin.`) : '';
      const sealed = d.sealed ? ` ${one ? "It's" : d.sealed === 1 ? '1 file is' : `${many(d.sealed, 'file')} are`} encrypted, so only Hizou can open ${one || d.sealed === 1 ? 'it' : 'them'}.` : '';
      say([what + only + sealed, d.failed > 0 && `${d.failed === 1 && !d.done ? '' : `${many(d.failed, 'file')} couldn't: `}${d.why}`].filter(Boolean).join(' '));
      close?.(); setOpen(null); setAsk(null); setOn(new Set());
      load();
      if (back) changed();
    }, say).finally(() => setWork(false));
  };
  const card = (b: Binned) => {
    const marked = on.has(b.key);
    return <div key={b.key} className={cx('hz-bin-card', marked && 'on')} data-bin={b.key}>
      <button type="button" className="hz-bin-open" aria-label={`${b.name}, ${left(b)}`} onClick={() => (on.size ? toggle(b) : setOpen(b))} onContextMenu={(e) => { e.preventDefault(); toggle(b); }}><Pic b={b} longest={360} />{b.video && <i className="hz-bin-film"><Icon name="film" size={14} /></i>}</button>
      <button type="button" className="hz-bin-tick" role="checkbox" aria-checked={marked} aria-label={`Select ${b.name}`} onClick={() => toggle(b)}><span>{marked && <Icon name="check" size={16} />}</span></button>
      <b>{b.name}</b><em>{left(b)}</em></div>;
  };
  const group = (name: string, about: string, list: Binned[], back: boolean) => list.length > 0 && <section className="hz-bin-group"><h2>{name} <small>{list.length.toLocaleString()}</small></h2><p>{about}</p>
    <div className="hz-row">{back && <Button disabled={work} icon="undo" onClick={() => setAsk({ list, what: 'back' })}>Restore all</Button>}<Button disabled={work} icon="trash" onClick={() => setAsk({ list, what: 'gone' })}>{back ? 'Empty' : 'Delete them all'}</Button></div>
    <div className="hz-bin-cards">{list.slice(0, most).map(card)}</div>{list.length > most && <Button onClick={() => setMost(most + 240)}>Show more</Button>}</section>;
  // These take the place of a picture that's there now.
  const swaps = (list: Binned[]) => list.filter((b) => b.older && b.here && !b.video).length;
  const back = (list: Binned[]) => {
    const n = swaps(list);
    if (!n) return 'They go back to where they were. Nothing that is there now is replaced.';
    return `${n === list.length ? (n === 1 ? 'This earlier version takes' : 'These earlier versions take') : `${many(n, 'earlier version')} ${n === 1 ? 'takes' : 'take'}`} the place of the ${n === 1 ? 'picture as it is' : 'pictures as they are'} now, which ${n === 1 ? 'is' : 'are'} then kept here for 30 days.${n < list.length ? ' The others go back to where they were.' : ''}`;
  };
  const plain = phone && deleted.some((b) => b.android);
  return <>
    {title(on.size, () => setOn(new Set()))}
    <div className={cx('hz-bin', phone ? 'ph-scroll ph-doc' : 'hz-doc')}>
      {all && !all.length && <div className="hz-none"><Icon name="trash" size={34} /><p>{phone ? 'What you delete stays here for 30 days, in case you want it back.' : 'What you delete from the vault stays here for 30 days, and so does a picture or video as it was before you edited it.'}</p></div>}
      {away > 0 && <p>{many(away, 'more file')} can't be found right now. Is {away === 1 ? 'its' : 'their'} drive or card connected?</p>}
      {all?.some((b) => b.stays) && <p>Hizou put back an older library. What was in its Bin stays here until you restore it or delete it yourself, because you may have restored it after that backup.</p>}
      {group('Deleted', plain && has ? "Encrypted files wait in Hizou. The others are in Android's bin, where other gallery apps can see them too." : 'After 30 days they go for good. If Hizou wasn\'t opened for over a month, they wait another 30.', deleted, true)}
      {group('Earlier versions', 'Pictures and videos as they were before they were edited or changed.', older, false)}
      {!phone && all && <p>Files that aren't encrypted go to the Windows Recycle Bin. Open it on your desktop to get those back.</p>}
    </div>
    {on.size > 0 && <div className="hz-bin-bar"><Button variant="primary" icon="undo" disabled={work} onClick={() => (swaps(picked) ? setAsk({ list: picked, what: 'back' }) : run('bin_restore', picked))}>Restore {on.size.toLocaleString()}</Button><Button variant="danger" icon="trash" disabled={work} onClick={() => setAsk({ list: picked, what: 'gone' })}>Delete now</Button></div>}
    {open && <Frame title={open.name} onClose={() => setOpen(null)}>{(close) => <div className="hz-bin-one"><Pic b={open} longest={1600} />
      <dl><dt>It was in</dt><dd className="hz-path">{shownPath(open.place)}</dd><dt>{open.older ? 'Replaced' : 'Deleted'}</dt><dd>{dateTime(open.at)}</dd><dt>Stays until</dt><dd>{open.stays ? 'you delete it' : dateTime(open.until)}</dd><dt>Size</dt><dd>{bytes(open.size)}</dd></dl>
      {open.stays && <p>This was in the Bin of an older library that Hizou put back. You may have restored it after that backup, so it's never deleted by itself.</p>}
      {open.older && <p>{open.here && !open.video ? 'This takes the place of the picture as it is now, which is then kept here for 30 days.' : 'This comes back as a file of its own, under another name if its own is taken.'}</p>}
      <div className="hz-row"><Button variant="primary" icon="undo" disabled={work} onClick={() => run('bin_restore', [open], close)}>Restore</Button><Button variant="danger" icon="trash" disabled={work} onClick={() => { setAsk({ list: [open], what: 'gone' }); close(); }}>Delete now</Button></div></div>}</Frame>}
    {ask && <Frame title={ask.what === 'back' ? `Restore ${many(ask.list.length, 'file')}?` : ask.list.length === 1 ? `Delete ${ask.list[0].name} for good?` : `Delete ${many(ask.list.length, 'file')} for good?`} onClose={() => setAsk(null)}>{(close) => <div className="hz-bin-one">
      <p>{ask.what === 'back' ? back(ask.list) : `${ask.list.length === 1 ? "It can't" : "They can't"} be brought back after this. ${bytes(ask.list.reduce((n, b) => n + b.size, 0))} of room comes free.${!phone && ask.list.some((b) => !b.older) ? ' An ordinary file that was deleted along with it is still in the Windows Recycle Bin, until you empty that too.' : ''}`}</p>
      <div className="hz-row">{ask.what === 'back' ? <Button variant="primary" disabled={work} onClick={() => run('bin_restore', ask.list, close)}>{ask.list.length === 1 ? 'Restore' : 'Restore them'}</Button> : <Button variant="danger" disabled={work} onClick={() => run('bin_delete', ask.list, close)}>Delete for good</Button>}<Button disabled={work} onClick={close}>{ask.what === 'back' ? 'Not now' : 'Keep'}</Button></div></div>}</Frame>}
  </>;
}
