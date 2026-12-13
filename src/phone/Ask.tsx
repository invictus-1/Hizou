// The question before something is deleted on the phone. It says where each kind of file goes.
import { invoke } from '@tauri-apps/api/core';
import { useState } from 'react';
import { bytes, many, type Row } from '../model';
import type { Say } from '../Panels';
import { Button } from '../ui';
import { Sheet } from './Sheet';

type Done = { done: number; failed: number; why: string | null };

export function Ask({ rows, bin, pc, onClose, after, say }: { rows: Row[]; /** Android has a bin of its own. */ bin: boolean; /** How many more were picked that came from the PC. */ pc: number; onClose: () => void; after: () => void; say: Say }) {
  const [busy, setBusy] = useState(false);
  const one = rows.length === 1, only = rows.filter((r) => r.sealed === 2).length, plain = rows.length - only, it = one ? 'it' : 'them';
  const go = (close: () => void) => {
    setBusy(true);
    invoke<Done>('phone_delete', { files: rows.map((r) => r.id) }).then((d) => {
      say([d.done > 0 && `${many(d.done, 'file')} in the bin for 30 days.`, d.failed > 0 && `${many(d.failed, 'file')} couldn't be deleted.`, d.why].filter(Boolean).join(' '));
      after(); close();
    }, (e) => { setBusy(false); say(e); });
  };
  return (
    <Sheet title={one ? `Delete ${rows[0].name}?` : `Delete ${many(rows.length, 'file')}?`} onClose={onClose}>{(close) => <div className="ph-ask">
      <p>{plain === 0 ? `${one ? 'It stays' : 'They stay'} encrypted in Hizou's bin for 30 days, and then ${one ? 'it goes' : 'they go'} for good.`
        : only === 0 ? (bin ? `${one ? 'It goes' : 'They go'} to Android's bin for 30 days. Other gallery apps can still see ${it} there.` : `Hizou keeps ${it} in its bin for 30 days, and then ${one ? 'it goes' : 'they go'} for good.`)
          : `${many(only, 'encrypted file')} ${only === 1 ? 'stays' : 'stay'} encrypted in Hizou's bin for 30 days. ${plain.toLocaleString()} ${plain === 1 ? 'goes' : 'go'} to ${bin ? "Android's bin" : 'the bin as well'}.`} You can bring {it} back from Hizou's Bin. ({bytes(rows.reduce((n, r) => n + r.size, 0))})</p>
      {plain > 0 && <p><b>Do you use Google Photos, OneDrive or Samsung Cloud?</b> {one ? 'It' : 'They'} may disappear there too.</p>}
      {pc > 0 && <p>{many(pc, 'more file')} {pc === 1 ? 'is' : 'are'} in the folder from your PC. Hizou only reads that one, so {pc === 1 ? 'it stays' : 'they stay'}.</p>}
      <Button variant="danger" icon="trash" disabled={busy} onClick={() => go(close)}>{busy ? 'One moment…' : 'Delete'}</Button><Button disabled={busy} onClick={close}>Keep {it}</Button></div>}</Sheet>
  );
}
