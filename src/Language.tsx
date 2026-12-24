import { invoke } from '@tauri-apps/api/core';
import { useState } from 'react';
import { chosen, LANGS, said, tr, type Lang } from './words';
import { Pick } from './ui';
import { Choice } from './phone/Sheet';

/** Which language Hizou speaks, on the PC and on the phone. The page starts again in the new one. */
export function Language({ phone, say }: { phone?: boolean; say: (text: string) => void }) {
  const [now, setNow] = useState<Lang | 'system'>(chosen ?? 'system');
  const same = phone ? tr('Same as Android') : tr('Same as Windows');
  const pick = (lang: Lang | 'system') => {
    if (lang === now) return;
    setNow(lang);
    invoke('set_language', { lang }).then(() => location.reload(), (e) => { setNow(now); say(said(e)); });
  };
  return (
    <section><h2>{tr('Language')}</h2>{phone ? <Choice label={tr('Language')} bare value={now} options={[['system', same], ...LANGS]} onChange={pick} />
      : <Pick label={tr('Language')} value={now} options={{ system: same, ...Object.fromEntries(LANGS) } as Record<Lang | 'system', string>} onChange={pick} />}</section>
  );
}
