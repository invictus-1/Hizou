// The question before something is deleted on the phone. It says where each kind of file goes.
import { invoke } from '@tauri-apps/api/core';
import { useState } from 'react';
import { bytes, type Row } from '../model';
import type { Say } from '../Panels';
import { Button } from '../ui';
import { Sheet } from './Sheet';
import { gap, said, sentences, tr, trn } from '../words';

type Done = { done: number; failed: number; why: string | null };

export function Ask({ rows, bin, pc, onClose, after, say }: { rows: Row[]; /** Android has a bin of its own. */ bin: boolean; /** How many more were picked that came from the PC. */ pc: number; onClose: () => void; after: () => void; say: Say }) {
  const [busy, setBusy] = useState(false);
  const one = rows.length === 1, only = rows.filter((r) => r.sealed === 2).length, plain = rows.length - only, size = bytes(rows.reduce((n, r) => n + r.size, 0));
  const go = (close: () => void) => {
    setBusy(true);
    invoke<Done>('phone_delete', { files: rows.map((r) => r.id) }).then((d) => {
      say(sentences(d.done > 0 && trn('{n} files in the bin for 30 days.', d.done), d.failed > 0 && trn("{n} files couldn't be deleted.", d.failed), d.why && said(d.why)));
      after(); close();
    }, (e) => { setBusy(false); say(e); });
  };
  return (
    <Sheet title={one ? tr('Delete {name}?', { name: rows[0].name }) : trn('Delete {n} files?', rows.length)} onClose={onClose}>{(close) => <div className="ph-ask">
      <p>{sentences(...(plain === 0 ? [trn("They stay encrypted in Hizou's bin for 30 days, and then they go for good.", rows.length)]
        : only === 0 ? [bin ? trn("They go to Android's bin for 30 days. Other gallery apps can still see them there.", rows.length) : trn('Hizou keeps them in its bin for 30 days, and then they go for good.', rows.length)]
          : [trn("{n} encrypted files stay encrypted in Hizou's bin for 30 days.", only), bin ? trn("{n} others go to Android's bin.", plain) : trn('{n} others go to the bin as well.', plain)]),
        trn("You can bring them back from Hizou's Bin. ({size})", rows.length, { size }))}</p>
      {plain > 0 && <p><b>{tr('Do you use Google Photos, OneDrive or Samsung Cloud?')}</b>{gap()}{trn('They may disappear there too.', rows.length)}</p>}
      {pc > 0 && <p>{trn('{n} more files are in the folder from your PC. Hizou only reads that one, so they stay.', pc)}</p>}
      <Button variant="danger" icon="trash" disabled={busy} onClick={() => go(close)}>{busy ? tr('One moment…') : tr('Delete')}</Button><Button disabled={busy} onClick={close}>{one ? tr('Keep it') : tr('Keep them')}</Button></div>}</Sheet>
  );
}
