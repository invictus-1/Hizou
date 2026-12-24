// The hall behind the gate, as on the PC, with its doors in reach of a thumb.
import { useEffect, useMemo, useState } from 'react';
import { DOORS, Drawn, inside, inView } from '../Home';
import { type Library, type View } from '../model';
import { still } from '../motion';
import { Button, cx, IconButton } from '../ui';
import { palette, scene } from '../worlds';
import { tr, trn } from '../words';

export function Hall({ lib, job, lit, world, go, surprise, worlds, settings, unlock, shut }: {
  lib: Library | null; job: string; lit: boolean; world: string; go: (v: View) => void; surprise: () => void; worlds: () => void; settings: () => void; unlock: () => void; shut: () => void;
}) {
  const [into, setInto] = useState(-1);
  const counts = useMemo(() => DOORS.map((d) => (lib ? d.n(lib) : '')), [lib]);
  const shelves = useMemo(() => DOORS.map((d, i) => inside(d.things, i, palette(world))), [world]);
  const place = useMemo(() => scene(world), [world]);
  // A door chosen before the library is in is walked through as soon as it is.
  useEffect(() => {
    if (into < 0 || !lib) return;
    const t = setTimeout(() => go(DOORS[into].to), still() ? 0 : 260);
    return () => clearTimeout(t);
  }, [into, !lib]);
  return (
    <div className={cx('hm ph-hall', 'w-' + world, lit && 'lit', into >= 0 && 'going')}>
      <div className="hm-wall"><Drawn className="ws" html={place} /><div className="hm-dim" /></div>
      {world === 'dark' && <div className="hm-light" />}
      <div className="ph-hall-top"><IconButton icon="settings" label={tr('Settings')} onClick={settings} />{lib?.hasGate && <IconButton icon="gate" label={tr('Close the gates')} onClick={shut} />}</div>
      <nav className="hm-doors" aria-label={tr('Where to?')}>
        {DOORS.map((d, i) => (
          <button key={d.sign} type="button" className={cx('hm-door', into === i && 'on')} onClick={() => setInto(i)}>
            <span className="hm-frame" aria-hidden="true"><Drawn className="hm-shelf" html={shelves[i]} /><span className="hm-glow" />
              <span className="hm-leaf hm-leaf-l"><b lang="ja">{d.sign}</b><i /></span><span className="hm-leaf hm-leaf-r"><b lang="ja">{d.sign}</b><i /></span></span>
            <span className="hm-plate"><b>{d.sign === '続' ? tr('Continue||a door on the phone, leads to what was begun') : d.name}</b><em>{counts[i]}</em></span>
          </button>))}
      </nav>
      <footer className="hm-floor">
        <div><h1>{tr('Where to?')}</h1><p role="status">{job || (lib ? trn('{n} files on this phone', inView(lib, () => true)) : tr('Opening your library…'))}</p></div>
        <div className="ph-hall-acts"><Button icon="dice" onClick={surprise}>{tr('Surprise me')}</Button><Button icon="image" onClick={worlds}>{tr('Change world')}</Button>
          {lib?.locked && lib.hasPin && <Button icon="lock" onClick={unlock}>{tr('Private folders')}</Button>}</div>
      </footer>
    </div>
  );
}
