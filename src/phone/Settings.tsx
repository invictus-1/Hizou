import { invoke } from '@tauri-apps/api/core';
import { many, type Library } from '../model';
import { THEMES, type Say } from '../Panels';
import { Button, IconButton } from '../ui';
import { SURPRISE, WORLDS } from '../worlds';
import { Choice } from './Sheet';

/** The worlds, and the plain colors. */
export function Worlds({ theme, setTheme, plain }: { theme: string; setTheme: (t: string) => void; plain?: boolean }) {
  const swatches = (list: Record<string, string>) => Object.entries(list).map(([id, name]) => <button key={id} type="button" data-theme={id} aria-pressed={theme === id} onClick={() => setTheme(id)}><i />{name}</button>);
  return <><div className="hz-themes">{swatches(WORLDS)}<button type="button" aria-pressed={theme === SURPRISE} onClick={() => setTheme(SURPRISE)}><i className="hz-any" />A different one every time</button></div>
    {plain && <><h3>Or just colors, with the storehouse doors</h3><div className="hz-themes">{swatches(THEMES)}</div></>}</>;
}

export function Settings({ lib, from, away, patience, setPatience, theme, setTheme, autoTurn, setAutoTurn, shut, bring, back, say }: {
  lib: Library | null; from: string | null; /** Files in the library that aren't on this phone. */ away: number; patience: number; setPatience: (m: number) => void;
  theme: string; setTheme: (t: string) => void; autoTurn: boolean; setAutoTurn: (on: boolean) => void; shut: () => void; bring: () => void; back: () => void; say: Say;
}) {
  return (
    <div className="ph-page"><header className="ph-bar"><IconButton icon="back" label="Back" onClick={back} /><b>Settings</b></header>
      <div className="ph-scroll ph-doc">
        {lib?.hasGate && <section><h2>The gates</h2>
          <Choice label="They close by themselves after you leave Hizou" value={patience} options={[[0, 'At once'], [1, 'After a minute'], [5, 'After 5 minutes'], [15, 'After 15 minutes'], [-1, 'Never']]} onChange={(minutes) => invoke('phone_patience', { minutes }).then(() => setPatience(minutes), say)} />
          <Button icon="gate" onClick={shut}>Close the gates now</Button>
          <p>What's in Hizou doesn't show up in screenshots or among your recent apps.</p></section>}
        <section><h2>Your library</h2>
          <p>{many(lib?.rows.length ?? 0, 'file')} on this phone.{away > 0 && ` ${many(away, 'more file')} ${away === 1 ? 'is' : 'are'} in the library but not in the folder you copied, so ${away === 1 ? "it isn't" : "they aren't"} shown.`}</p>
          {from && <p className="hz-path">{from}</p>}
          <p>Hizou only reads this folder. Favorites, tags and counts you change here stay on this phone, and opening a newer copy replaces them.</p>
          <Button icon="folder" onClick={bring}>Open a newer copy, or another one</Button></section>
        <section><h2>Videos</h2><Choice label="When one opens" value={autoTurn ? 1 : 0} options={[[1, 'Turn it the way it fits'], [0, 'Leave it as I hold the phone']]} onChange={(v) => setAutoTurn(!!v)} /></section>
        <section><h2>World</h2><Worlds theme={theme} setTheme={setTheme} plain /></section>
        <section><h2>Internet</h2><p>Hizou on the phone doesn't have Android's permission for the internet. It can't send or fetch anything, not even by mistake.</p></section>
      </div></div>
  );
}
