import { invoke } from '@tauri-apps/api/core';
import { useEffect, useState } from 'react';
import { bytes, many, type Library } from '../model';
import { THEMES, type Say } from '../Panels';
import { Problems } from '../Problems';
import { Button, Icon, IconButton } from '../ui';
import { SURPRISE, WORLDS } from '../worlds';
import type { VaultJob, VaultStatus } from '../vaultText';
import { getOwn, type Own, type OwnFolder } from './Own';
import { Change, FingerSheet, Keep, kept, Keys, Looking, PinSheet, Progress, Ready, Remove } from './Safe';
import { last, type Start, type What } from './Setup';
import { Choice } from './Sheet';
import { gap, sentences, tr, trn } from '../words';
import { Language } from '../Language';

/** The worlds, and the plain colors. */
export function Worlds({ theme, setTheme, plain }: { theme: string; setTheme: (t: string) => void; plain?: boolean }) {
  const swatches = (list: Record<string, string>) => Object.entries(list).map(([id, name]) => <button key={id} type="button" data-theme={id} aria-pressed={theme === id} onClick={() => setTheme(id)}><i />{name}</button>);
  return <><div className="hz-themes">{swatches(WORLDS)}<button type="button" aria-pressed={theme === SURPRISE} onClick={() => setTheme(SURPRISE)}><i className="hz-any" />{tr('A different one every time')}</button></div>
    {plain && <><h3>{tr('Or just colors, with the storehouse doors')}</h3><div className="hz-themes">{swatches(THEMES)}</div></>}</>;
}

export function Settings({ unlock, lib, job, vault, start, reload, from, away, patience, setPatience, shots, setShots, theme, setTheme, autoTurn, setAutoTurn, film, setFilm, openBin, shut, bring, back, say }: {
  /** Asks for the PIN. */ unlock: () => void;
  lib: Library | null; /** What's being done in the background. */ job: string; vault: VaultJob; start: Start; reload: () => void; from: string | null; /** Files in the library that aren't on this phone. */ away: number; patience: number; setPatience: (m: number) => void;
  /** Are screenshots allowed? */ shots: boolean; setShots: (on: boolean) => void; theme: string; setTheme: (t: string) => void; autoTurn: boolean; setAutoTurn: (on: boolean) => void; film: boolean; setFilm: (on: boolean) => void; openBin: () => void; shut: () => void; bring: (what: What) => void; back: () => void; say: Say;
}) {
  const [got, setOwn] = useState<{ own: Own; locked: boolean } | null>(null), [asked, setAsked] = useState<OwnFolder | null>(null), [s, setS] = useState<VaultStatus | null>(null);
  const [page, setPage] = useState<'' | 'gate' | 'change' | 'ready'>(''), [plan, setPlan] = useState<{ id: number; guard: number } | null>(null), [removing, setRemoving] = useState(false), [pinning, setPinning] = useState(false), [touching, setTouching] = useState(false), [finger, setFinger] = useState<{ on: boolean; can: string } | null>(null);
  const feel = () => invoke<{ on: boolean; can: string }>('finger').then(setFinger, () => {});
  useEffect(() => { feel(); }, [page]);
  const locked = !!lib?.locked, own = got?.locked === locked ? got.own : null; // Nothing from before they were hidden stays on the screen.
  useEffect(() => { getOwn().then((own) => setOwn({ own, locked }), say); invoke<VaultStatus>('vault_status').then(setS, say); }, [lib, !vault]);
  const remove = (f: OwnFolder) => invoke('phone_remove', { id: f.id }).then(() => { say(tr('{name} is out of Hizou. Its files are still on your phone, and its favorites and tags come back if you add it again.', { name: last(f.path) })); reload(); }, say);
  const run = (cmd: string, args: object = {}) => { invoke(cmd, args as any).catch(say); };
  const now = s?.dirs.find((d) => d.now), folders = own?.folders ?? [], going = vault ?? s?.running ?? null, busy = !!going;
  const gone = s?.dirs.every((d) => d.here) ? folders.reduce((n, f) => n + f.lost, 0) : 0;
  const guarded = folders.filter((f) => f.guard > 0 && f.there), left = guarded.reduce((n, f) => n + f.files - f.sealed, 0), extra = guarded.filter((f) => f.guard === 2 && f.originals > 0);
  /** Everything that's needed first, then the folder is kept that way from here on. */
  const keep = async (p: { id: number; guard: number }) => {
    if (p.guard > 0) { setPlan(p); return setPage('ready'); }
    try { const f = folders.find((x) => x.id === p.id); await (f?.sealed ? invoke('vault_put_back', { root: p.id }) : invoke('vault_guard', { root: p.id, guard: 0 })); reload(); } catch (e) { say(e); }
  };
  const begin = async () => { setPage(''); try { await invoke('vault_guard', { root: plan!.id, guard: plan!.guard }); await invoke('vault_encrypt'); } catch (e) { say(e); } reload(); };
  /** Out of sight until the PIN is typed, or not any more. */
  const hide = (f: OwnFolder) => {
    const r = lib?.roots.find((x) => x.id === f.id);
    if (!r) return;
    if (!lib!.hasPin) { setPinning(true); return; }
    const on = !r.private;
    invoke('set_root', { ...r, private: on }).then(() => { say(on ? sentences(tr('{name} only shows with your PIN now.', { name: last(f.path) }), !(f.sealed && !f.originals) && tr('Other apps still see it.')) : tr('{name} shows without the PIN again.', { name: last(f.path) })); reload(); }, say);
  };
  if (page === 'ready') return <Ready skip {...{ start, say }} has={!!lib?.hasGate} cancel={() => setPage('')} done={begin} open={() => bring('left')} />;
  if (page === 'gate') return <Keys gate has={false} pc={false} cancel={() => setPage('')} done={() => { setPage(''); reload(); }} />;
  if (page === 'change') return <Change sealed={!!s?.on} cancel={() => setPage('')} done={(news) => { setPage(''); say(news); reload(); }} />;
  return (
    <div className="ph-page"><header className="ph-bar"><IconButton icon="back" label={tr('Back')} onClick={back} /><b>{tr('Settings')}</b></header>
      <div className="ph-scroll ph-doc">
        {lib?.hasGate && <section><h2>{tr('The gates')}</h2>
          <Choice label={tr('They close by themselves after you leave Hizou')} value={patience} options={[[0, tr('At once')], [1, tr('After a minute')], [5, tr('After 5 minutes')], [15, tr('After 15 minutes')], [-1, tr('Never')]]} onChange={(minutes) => invoke('phone_patience', { minutes }).then(() => setPatience(minutes), say)} />
          <Button icon="gate" onClick={shut}>{tr('Close the gates now')}</Button>
          {!from && <Button onClick={() => setPage('change')}>{tr('Change the password')}</Button>}
          {finger && finger.can !== 'none' && (finger.on ? <Button icon="finger" onClick={() => invoke('finger_off').then(() => { say(tr('Only your password opens the gates now.')); feel(); }, say)}>{tr('Stop using the fingerprint')}</Button>
            : <Button icon="finger" onClick={() => (finger.can === 'empty' ? say(tr("Add a fingerprint in your phone's own settings first.")) : setTouching(true))}>{tr('Open with a fingerprint')}</Button>)}</section>}
        {lib && !lib.hasGate && <section><h2>{tr('The gates')}</h2><p>{tr('Right now they open for anyone who has your phone in their hand.')}</p><Button icon="lock" onClick={() => setPage('gate')}>{tr('Set a password')}</Button></section>}
        {!start.access && <section><h2>{tr('Reading files')}</h2><p>{tr("Android doesn't let Hizou read your files any more, so nothing new can be shown.")}</p><Button variant="primary" onClick={() => invoke('phone_allow').catch(say)}>{tr('Allow reading files')}</Button></section>}
        <section><h2>{tr('Folders on this phone')}</h2>
          {own?.folders.length ? <><p>{tr("Tap one to choose how it's kept.")}</p><div className="ph-own">{own.folders.map((f) => <button key={f.id} type="button" onClick={() => setAsked(f)}><Icon name={f.guard ? 'lock' : 'folder'} /><span><b>{last(f.path)}</b>{f.there || (f.sealed > 0 && f.sealed === f.files) ? `${many(f.files, 'file')}, ${bytes(f.bytes)}` : tr("Can't be reached. Is the SD card in?")}</span><em>{lib?.roots.find((r) => r.id === f.id)?.private ? tr('{kept}, hidden', { kept: kept(f) }) : kept(f)}</em><Icon name="next" size={16} /></button>)}</div></>
            : <p>{tr('Hizou can also show the photos and videos that are on this phone. They stay where they are.')}</p>}
          {gone > 0 && <p className="hz-wrong" role="alert">{now ? trn("{n} encrypted files aren't in {folder} any more. Did another app tidy up? Look in its bin or in your own copy of that folder, and put them back.", gone, { folder: last(now.path) }) : trn("{n} encrypted files aren't in their folder any more. Did another app tidy up? Look in its bin or in your own copy of that folder, and put them back.", gone)}</p>}
          {going ? <Progress job={going} /> : job ? <p role="status">{job}</p> : <>
            {left > 0 && now && <><p>{trn("{n} files in these folders aren't encrypted yet.", left)}</p><Button variant="primary" icon="lock" onClick={() => run('vault_encrypt')}>{left === 1 ? tr('Encrypt it') : tr('Encrypt them')}</Button></>}
            {extra.length > 0 && <><p>{trn('{n} originals of encrypted files are still in {folders}.', extra.reduce((n, f) => n + f.originals, 0), { folders: extra.map((f) => last(f.path)).join(', ') })}</p><Button variant="danger" icon="trash" onClick={() => setRemoving(true)}>{tr('Remove the originals…')}</Button></>}</>}
          <Button icon="plus" onClick={() => bring('own')}>{tr('Add folders')}</Button></section>
        {lib && <section><h2>{tr('Private folders')}</h2>
          <p>{lib.hasPin ? (lib.locked ? tr('They stay out of sight until you type the PIN.') : tr('They show right now, until you hide them or have been away from Hizou for a while.')) : tr('With a PIN, folders can stay out of sight until you type it, also ones in the vault. This hides them inside Hizou only.')}</p>
          {lib.hasPin && <Button icon="lock" onClick={() => (lib.locked ? unlock() : invoke('lock').then(() => { say(tr('They are out of sight again.')); reload(); }, say))}>{lib.locked ? tr('Type the PIN') : tr('Hide them now')}</Button>}
          <Button onClick={() => setPinning(true)}>{lib.hasPin ? tr('Change the PIN') : tr('Choose a PIN')}</Button></section>}
        {lib && <section><h2>{tr('Screenshots')}</h2>
          <Choice label={tr('Screenshots and screen recordings of Hizou')} value={shots ? 1 : 0} options={[[0, tr('Keep Hizou out of them')], [1, tr('Allow them')]]} onChange={(v) => invoke('phone_shots', { on: !!v }).then(() => setShots(!!v), say)} />
          <p>{shots ? tr('They show what Hizou shows, also encrypted files, and so do other apps that record or share your screen. Private folders and the places where you type a password or PIN stay black.') : tr('In a screenshot or a recording, Hizou is only black.')}{gap()}{tr("Among your recent apps it's always blank.")}</p></section>}
        {s && <Looking {...{ s, from, busy, run, openBin }} again={reload} />}
        {start.left && <section><h2>{tr('From before')}</h2><p>{tr('An earlier Hizou on this phone left encrypted files behind.')}</p><Button icon="lock" onClick={() => bring('left')}>{tr('Open them again')}</Button></section>}
        <section><h2>{tr('Library from your PC')}</h2>
          {from ? <><p>{away > 0 && trn("{n} more files are in the library but not in the folder you copied, so they aren't shown.", away)}</p>
          <p className="hz-path">{from}</p>
          <p>{tr('Hizou only reads this folder. Favorites, tags and counts you change here stay on this phone, and opening a newer copy replaces them. Folders on this phone keep theirs.')}</p></> : <p>{tr("An encrypted copy of your PC's library opens here too, next to what's on the phone.")}</p>}
          <Button icon="folder" onClick={() => bring('pc')}>{from ? tr('Open a newer copy, or another one') : tr('Open a copy')}</Button></section>
        <section><h2>{tr('Videos')}</h2><Choice label={tr('When one opens')} value={autoTurn ? 1 : 0} options={[[1, tr('Turn it the way it fits')], [0, tr('Leave it as I hold the phone')]]} onChange={(v) => setAutoTurn(!!v)} /></section>
        <section><h2>{tr('Full screen')}</h2><Choice label={tr('Small pictures at the bottom')} value={film ? 1 : 0} options={[[1, tr('Show them')], [0, tr('Leave them out')]]} onChange={(v) => setFilm(!!v)} /></section>
        <section><h2>{tr('Bin')}</h2><p>{tr('What you delete waits there for 30 days.')}</p><Button icon="trash" onClick={openBin}>{tr('Open the Bin')}</Button></section>
        <Language phone say={say} />
        <section><h2>{tr('World')}</h2><Worlds theme={theme} setTheme={setTheme} plain /></section>
        <Problems phone sealed={!!s?.on} />
        <section><h2>{tr('Internet')}</h2><p>{tr("Hizou on the phone doesn't have Android's permission for the internet. It can't send or fetch anything, not even by mistake.")}</p></section>
      </div>
      {touching && <FingerSheet done={() => { say(tr('Your fingerprint opens the gates now, and your password still does.')); feel(); }} onClose={() => setTouching(false)} />}
      {pinning && <PinSheet has={!!lib?.hasPin} say={say} done={reload} onClose={() => setPinning(false)} />}
      {asked && <Keep hidden={!!lib?.roots.find((r) => r.id === asked.id)?.private} hide={() => hide(asked)} folder={folders.find((f) => f.id === asked.id) ?? asked} free={now ? now.free : Math.max(...start.places.map((p) => p.free ?? Infinity))} busy={busy || !!job} choose={(guard) => keep({ id: asked.id, guard })} left={start.left && !now ? () => bring('left') : null} take={() => remove(asked)} onClose={() => setAsked(null)} />}
      {removing && <Remove folders={extra} vault={now?.path ?? tr('Hizou Phone Vault')} bin={start.bin} onClose={() => setRemoving(false)} />}</div>
  );
}
