// The problem log (src-tauri/src/trouble.rs): what went wrong, where and on which day, without anything
// private. Nothing of it is ever sent. The whole report can be read before it's copied.
import { invoke } from '@tauri-apps/api/core';
import { useCallback, useEffect, useState } from 'react';
import { Button } from './ui';
import { locale, sentences, tr, trn } from './words';

type Entry = { when: string; version: string; place: string; what: string; fix: string; code: number; detail: string; spot: string; times: number };
type Log = { on: boolean; left: boolean; list: Entry[]; report: string };

/** "2026-12-12" as people write it. */
const day = (d: string) => new Date(`${d}T12:00`).toLocaleDateString(locale(), { month: 'long', day: 'numeric', year: 'numeric' });

export function Problems({ sealed, phone }: { /** Everything is encrypted, so the list is too. */ sealed: boolean; phone?: boolean }) {
  const [log, setLog] = useState<Log | null>(null), [open, setOpen] = useState(false);
  const [copied, setCopied] = useState<'' | 'yes' | 'no'>(''), /** The list couldn't be emptied or switched off, so it isn't shown as if it was. */ [stuck, setStuck] = useState(false);
  const read = useCallback(() => invoke<Log>('problem_log').then(setLog, () => {}), []);
  useEffect(() => void read(), [read, sealed]);
  if (!log) return null;
  const change = async (cmd: string, args?: { on: boolean }) => { setStuck(!(await invoke<boolean>(cmd, args).catch(() => false))); setCopied(''); await read(); };
  // What's on the screen, not what may have been added since.
  const copy = async () => setCopied(await navigator.clipboard.writeText(log.report).then(() => 'yes' as const, () => 'no' as const));
  return (
    <section className="hz-problems" id="problems"><h2>{tr('Problems')}</h2>
      <p>{sentences(tr("When something goes wrong, Hizou notes what, where and on which day, so it's easier to fix. It never notes names, places, passwords or the time of day, and it never sends anything. Entries go by themselves after 30 days."), sealed && tr('The list is encrypted with your library.'))}</p>
      {log.list.length ? <>
        <ul>{log.list.map((p, i) => <li key={i}><b>{tr(p.place)}</b><em>{day(p.when)}{p.times > 1 && ` · ${trn('{n} times', p.times)}`}</em><p>{tr(p.what)}</p><p>{tr(p.fix)}</p></li>)}</ul>
        {open && <><p>{tr('This is all that gets copied. Paste it wherever you ask for help.')}</p><pre tabIndex={0} aria-label={tr('The report')}>{log.report}</pre></>}
        <div className="hz-row">{open ? <Button variant="primary" icon="copy" onClick={copy}>{tr('Copy report')}</Button> : <Button onClick={() => setOpen(true)}>{tr('Show the report')}</Button>}<Button onClick={() => change('problem_clear')}>{tr('Delete all')}</Button>
          <span aria-live="polite">{copied === 'yes' ? tr('Copied.') : copied === 'no' ? (phone ? tr("Couldn't copy it. Hold your finger on the text above instead.") : tr("Couldn't copy it. Select the text above instead.")) : ''}</span></div>
      </> : <p>{log.on ? tr('The list is empty.') : tr('Nothing is noted.')}</p>}
      <label className="hz-check hz-flush"><input type="checkbox" checked={log.on} onChange={(e) => change('problem_record', { on: e.target.checked })} />{tr('Keep a list of problems')}</label>
      {log.on && log.list.length > 0 && <p>{tr('Switching it off also deletes the list.')}</p>}
      {log.left && !stuck && <p role="alert" className="hz-wrong">{tr('An older copy of this list is still readable on your disk, because another program has it open. Hizou keeps trying to delete it.')}</p>}
      {stuck && <p role="alert" className="hz-wrong">{tr("That didn't work, so nothing has changed. Another program may be using the list. Wait a moment and try again.")}</p>}
    </section>
  );
}
