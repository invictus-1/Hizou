import { invoke } from '@tauri-apps/api/core';
import { useEffect, useState } from 'react';
import { bytes, many, type Library } from '../model';
import { THEMES, type Say } from '../Panels';
import { Problems } from '../Problems';
import { Button, Icon, IconButton } from '../ui';
import { SURPRISE, WORLDS } from '../worlds';
import type { VaultJob, VaultStatus } from '../vaultText';
import { getOwn, type Own, type OwnFolder } from './Own';
import { Change, Keep, kept, Keys, Looking, Progress, Remove, Where } from './Safe';
import { last, type Start, type What } from './Setup';
import { Choice } from './Sheet';

/** The worlds, and the plain colors. */
export function Worlds({ theme, setTheme, plain }: { theme: string; setTheme: (t: string) => void; plain?: boolean }) {
  const swatches = (list: Record<string, string>) => Object.entries(list).map(([id, name]) => <button key={id} type="button" data-theme={id} aria-pressed={theme === id} onClick={() => setTheme(id)}><i />{name}</button>);
  return <><div className="hz-themes">{swatches(WORLDS)}<button type="button" aria-pressed={theme === SURPRISE} onClick={() => setTheme(SURPRISE)}><i className="hz-any" />A different one every time</button></div>
    {plain && <><h3>Or just colors, with the storehouse doors</h3><div className="hz-themes">{swatches(THEMES)}</div></>}</>;
}

export function Settings({ lib, job, vault, start, reload, from, away, patience, setPatience, theme, setTheme, autoTurn, setAutoTurn, film, setFilm, openBin, shut, bring, back, say }: {
  lib: Library | null; /** What's being done in the background. */ job: string; vault: VaultJob; start: Start; reload: () => void; from: string | null; /** Files in the library that aren't on this phone. */ away: number; patience: number; setPatience: (m: number) => void;
  theme: string; setTheme: (t: string) => void; autoTurn: boolean; setAutoTurn: (on: boolean) => void; film: boolean; setFilm: (on: boolean) => void; openBin: () => void; shut: () => void; bring: (what: What) => void; back: () => void; say: Say;
}) {
  const [own, setOwn] = useState<Own | null>(null), [asked, setAsked] = useState<OwnFolder | null>(null), [s, setS] = useState<VaultStatus | null>(null);
  const [page, setPage] = useState<'' | 'gate' | 'change' | 'keys' | 'where'>(''), [plan, setPlan] = useState<{ id: number; guard: number } | null>(null), [removing, setRemoving] = useState(false);
  useEffect(() => { getOwn().then(setOwn, say); invoke<VaultStatus>('vault_status').then(setS, say); }, [lib, !vault]);
  const remove = (f: OwnFolder) => invoke('phone_remove', { id: f.id }).then(() => { say(`${last(f.path)} is out of Hizou. Its files are still on your phone, and its favorites and tags come back if you add it again.`); reload(); }, say);
  const run = (cmd: string, args: object = {}) => { invoke(cmd, args as any).catch(say); };
  const now = s?.dirs.find((d) => d.now), folders = own?.folders ?? [], going = vault ?? s?.running ?? null, busy = !!going;
  const gone = s?.dirs.every((d) => d.here) ? folders.reduce((n, f) => n + f.lost, 0) : 0;
  const guarded = folders.filter((f) => f.guard > 0 && f.there), left = guarded.reduce((n, f) => n + f.files - f.sealed, 0), extra = guarded.filter((f) => f.guard === 2 && f.originals > 0);
  /** Everything that's needed first, then the folder is kept that way from here on. */
  const keep = async (p: { id: number; guard: number }, place?: string) => {
    try {
      if (p.guard === 0) { const f = folders.find((x) => x.id === p.id); await (f?.sealed ? invoke('vault_put_back', { root: p.id }) : invoke('vault_guard', { root: p.id, guard: 0 })); reload(); return; }
      const st = await invoke<VaultStatus>('vault_status');
      setPlan(p);
      if (!st.on) return setPage('keys');
      if (!st.dirs.some((d) => d.now)) {
        const at = place ?? (start.places.length === 1 ? start.places[0].path : null);
        if (!at) return setPage('where');
        await invoke('phone_vault', { place: at });
      }
      setPage('');
      await invoke('vault_guard', { root: p.id, guard: p.guard });
      await invoke('vault_encrypt');
      reload();
    } catch (e) { setPage(''); say(e); }
  };
  const back2 = () => setPage('');
  if (page === 'keys') return <Keys has={!!lib?.hasGate} pc={!from} cancel={back2} done={() => { setPage(''); reload(); if (plan) after(plan); }} />;
  if (page === 'where') return <Where start={start} cancel={back2} choose={(place) => keep(plan!, place)} />;
  if (page === 'gate') return <Keys gate has={false} pc={false} cancel={back2} done={() => { setPage(''); reload(); }} />;
  if (page === 'change') return <Change sealed={!!s?.on} cancel={back2} done={(said) => { setPage(''); say(said); reload(); }} />;
  /** Once the library itself is encrypted: that job has to be done first. */
  async function after(p: { id: number; guard: number }) {
    for (let i = 0; i < 600; i++) { const st = await invoke<VaultStatus>('vault_status').catch(() => null); if (!st) return; if (!st.running) return keep(p); await new Promise((r) => setTimeout(r, 200)); }
  }
  return (
    <div className="ph-page"><header className="ph-bar"><IconButton icon="back" label="Back" onClick={back} /><b>Settings</b></header>
      <div className="ph-scroll ph-doc">
        {lib?.hasGate && <section><h2>The gates</h2>
          <Choice label="They close by themselves after you leave Hizou" value={patience} options={[[0, 'At once'], [1, 'After a minute'], [5, 'After 5 minutes'], [15, 'After 15 minutes'], [-1, 'Never']]} onChange={(minutes) => invoke('phone_patience', { minutes }).then(() => setPatience(minutes), say)} />
          <Button icon="gate" onClick={shut}>Close the gates now</Button>
          {!from && <Button onClick={() => setPage('change')}>Change the password</Button>}
          <p>What's in Hizou doesn't show up in screenshots or among your recent apps.</p></section>}
        {lib && !lib.hasGate && <section><h2>The gates</h2><p>Right now they open for anyone who has your phone in their hand.</p><Button icon="lock" onClick={() => setPage('gate')}>Set a password</Button></section>}
        {!start.access && <section><h2>Reading files</h2><p>Android doesn't let Hizou read your files any more, so nothing new can be shown.</p><Button variant="primary" onClick={() => invoke('phone_allow').catch(say)}>Allow reading files</Button></section>}
        <section><h2>Folders on this phone</h2>
          {own?.folders.length ? <><p>Tap one to choose how it's kept.</p><div className="ph-own">{own.folders.map((f) => <button key={f.id} type="button" onClick={() => setAsked(f)}><Icon name={f.guard ? 'lock' : 'folder'} /><span><b>{last(f.path)}</b>{f.there || (f.sealed > 0 && f.sealed === f.files) ? `${many(f.files, 'file')}, ${bytes(f.bytes)}` : "Can't be reached. Is the SD card in?"}</span><em>{kept(f)}</em><Icon name="next" size={16} /></button>)}</div></>
            : <p>Hizou can also show the photos and videos that are on this phone. They stay where they are.</p>}
          {gone > 0 && <p className="hz-wrong" role="alert">{many(gone, 'encrypted file')} {gone === 1 ? "isn't" : "aren't"} in {now ? last(now.path) : 'their folder'} any more. Did another app tidy up? Look in its bin or in your own copy of that folder, and put {gone === 1 ? 'it' : 'them'} back.</p>}
          {going ? <Progress job={going} /> : job ? <p role="status">{job}</p> : <>
            {left > 0 && now && <><p>{many(left, 'file')} in these folders {left === 1 ? "isn't" : "aren't"} encrypted yet.</p><Button variant="primary" icon="lock" onClick={() => run('vault_encrypt')}>Encrypt {left === 1 ? 'it' : 'them'}</Button></>}
            {extra.length > 0 && <><p>{many(extra.reduce((n, f) => n + f.originals, 0), 'original')} of encrypted files {extra.reduce((n, f) => n + f.originals, 0) === 1 ? 'is' : 'are'} still in {extra.map((f) => last(f.path)).join(', ')}.</p><Button variant="danger" icon="trash" onClick={() => setRemoving(true)}>Remove the originals…</Button></>}</>}
          <Button icon="plus" onClick={() => bring('own')}>Add folders</Button></section>
        {s && <Looking {...{ s, from, busy, run, openBin }} />}
        {start.left && <section><h2>From before</h2><p>An earlier Hizou on this phone left encrypted files behind.</p><Button icon="lock" onClick={() => bring('left')}>Open them again</Button></section>}
        <section><h2>Library from your PC</h2>
          {from ? <><p>{away > 0 && `${many(away, 'more file')} ${away === 1 ? 'is' : 'are'} in the library but not in the folder you copied, so ${away === 1 ? "it isn't" : "they aren't"} shown.`}</p>
          <p className="hz-path">{from}</p>
          <p>Hizou only reads this folder. Favorites, tags and counts you change here stay on this phone, and opening a newer copy replaces them. Folders on this phone keep theirs.</p></> : <p>An encrypted copy of your PC's library opens here too, next to what's on the phone.</p>}
          <Button icon="folder" onClick={() => bring('pc')}>{from ? 'Open a newer copy, or another one' : 'Open a copy'}</Button></section>
        <section><h2>Videos</h2><Choice label="When one opens" value={autoTurn ? 1 : 0} options={[[1, 'Turn it the way it fits'], [0, 'Leave it as I hold the phone']]} onChange={(v) => setAutoTurn(!!v)} /></section>
        <section><h2>Full screen</h2><Choice label="Small pictures at the bottom" value={film ? 1 : 0} options={[[1, 'Show them'], [0, 'Leave them out']]} onChange={(v) => setFilm(!!v)} /></section>
        <section><h2>Bin</h2><p>What you delete waits there for 30 days.</p><Button icon="trash" onClick={openBin}>Open the Bin</Button></section>
        <section><h2>World</h2><Worlds theme={theme} setTheme={setTheme} plain /></section>
        <Problems phone sealed={!!s?.on} />
        <section><h2>Internet</h2><p>Hizou on the phone doesn't have Android's permission for the internet. It can't send or fetch anything, not even by mistake.</p></section>
      </div>
      {asked && <Keep folder={folders.find((f) => f.id === asked.id) ?? asked} free={now ? now.free : Math.max(...start.places.map((p) => p.free ?? Infinity))} busy={busy || !!job} choose={(guard) => keep({ id: asked.id, guard })} left={start.left && !now ? () => bring('left') : null} take={() => remove(asked)} onClose={() => setAsked(null)} />}
      {removing && <Remove folders={extra} vault={now?.path ?? 'Hizou Phone Vault'} bin={start.bin} onClose={() => setRemoving(false)} />}</div>
  );
}
