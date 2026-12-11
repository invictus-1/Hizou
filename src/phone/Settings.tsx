import { invoke } from '@tauri-apps/api/core';
import { useEffect, useState } from 'react';
import { bytes, many, type Library } from '../model';
import { THEMES, type Say } from '../Panels';
import { Button, IconButton } from '../ui';
import { SURPRISE, WORLDS } from '../worlds';
import { getOwn, type Own, type OwnFolder } from './Own';
import { last, type What } from './Setup';
import { Choice, Sheet } from './Sheet';

/** The worlds, and the plain colors. */
export function Worlds({ theme, setTheme, plain }: { theme: string; setTheme: (t: string) => void; plain?: boolean }) {
  const swatches = (list: Record<string, string>) => Object.entries(list).map(([id, name]) => <button key={id} type="button" data-theme={id} aria-pressed={theme === id} onClick={() => setTheme(id)}><i />{name}</button>);
  return <><div className="hz-themes">{swatches(WORLDS)}<button type="button" aria-pressed={theme === SURPRISE} onClick={() => setTheme(SURPRISE)}><i className="hz-any" />A different one every time</button></div>
    {plain && <><h3>Or just colors, with the storehouse doors</h3><div className="hz-themes">{swatches(THEMES)}</div></>}</>;
}

export function Settings({ lib, job, reload, from, away, patience, setPatience, theme, setTheme, autoTurn, setAutoTurn, shut, bring, back, say }: {
  lib: Library | null; /** What's being done in the background. */ job: string; reload: () => void; from: string | null; /** Files in the library that aren't on this phone. */ away: number; patience: number; setPatience: (m: number) => void;
  theme: string; setTheme: (t: string) => void; autoTurn: boolean; setAutoTurn: (on: boolean) => void; shut: () => void; bring: (what: What) => void; back: () => void; say: Say;
}) {
  const [own, setOwn] = useState<Own | null>(null), [asked, setAsked] = useState<OwnFolder | null>(null);
  useEffect(() => { getOwn().then(setOwn, say); }, [lib]);
  const remove = (f: OwnFolder) => invoke('phone_remove', { id: f.id }).then(() => { say(`${last(f.path)} is out of Hizou. Its files are still on your phone.`); reload(); }, say);
  return (
    <div className="ph-page"><header className="ph-bar"><IconButton icon="back" label="Back" onClick={back} /><b>Settings</b></header>
      <div className="ph-scroll ph-doc">
        {lib?.hasGate && <section><h2>The gates</h2>
          <Choice label="They close by themselves after you leave Hizou" value={patience} options={[[0, 'At once'], [1, 'After a minute'], [5, 'After 5 minutes'], [15, 'After 15 minutes'], [-1, 'Never']]} onChange={(minutes) => invoke('phone_patience', { minutes }).then(() => setPatience(minutes), say)} />
          <Button icon="gate" onClick={shut}>Close the gates now</Button>
          <p>What's in Hizou doesn't show up in screenshots or among your recent apps.</p></section>}
        <section><h2>Folders on this phone</h2>
          {own?.folders.length ? <div className="ph-own">{own.folders.map((f) => <div key={f.id}><span><b>{last(f.path)}</b>{f.there ? `${many(f.files, 'file')}, ${bytes(f.bytes)}` : "Can't be reached. Is the SD card in?"}</span><IconButton icon="close" label={`Take ${last(f.path)} out of Hizou`} onClick={() => setAsked(f)} /></div>)}</div>
            : <p>Hizou can also show the photos and videos that are on this phone. They stay where they are.</p>}
          {job && <p role="status">{job}</p>}
          <Button icon="plus" onClick={() => bring('own')}>Add folders</Button></section>
        <section><h2>Library from your PC</h2>
          {from ? <><p>{away > 0 && `${many(away, 'more file')} ${away === 1 ? 'is' : 'are'} in the library but not in the folder you copied, so ${away === 1 ? "it isn't" : "they aren't"} shown.`}</p>
          <p className="hz-path">{from}</p>
          <p>Hizou only reads this folder. Favorites, tags and counts you change here stay on this phone, and opening a newer copy replaces them. Folders on this phone keep theirs.</p></> : <p>An encrypted copy of your PC's library opens here too, next to what's on the phone.</p>}
          <Button icon="folder" onClick={() => bring('pc')}>{from ? 'Open a newer copy, or another one' : 'Open a copy'}</Button></section>
        <section><h2>Videos</h2><Choice label="When one opens" value={autoTurn ? 1 : 0} options={[[1, 'Turn it the way it fits'], [0, 'Leave it as I hold the phone']]} onChange={(v) => setAutoTurn(!!v)} /></section>
        <section><h2>World</h2><Worlds theme={theme} setTheme={setTheme} plain /></section>
        <section><h2>Internet</h2><p>Hizou on the phone doesn't have Android's permission for the internet. It can't send or fetch anything, not even by mistake.</p></section>
      </div>
      {asked && <Sheet title={`Take ${last(asked.path)} out of Hizou?`} onClose={() => setAsked(null)}>{(close) => <div className="ph-ask"><p>Its files stay on your phone, where they are. Favorites, tags and counts come back if you add it again.</p><Button variant="primary" onClick={() => { remove(asked); close(); }}>Take it out</Button><Button onClick={close}>Keep it</Button></div>}</Sheet>}</div>
  );
}
