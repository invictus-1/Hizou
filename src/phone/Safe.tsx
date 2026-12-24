// How the phone's own folders are kept: as they are, with an encrypted copy, or only in Hizou.
// src-tauri/src/secure.rs does the work, the same as on the PC.
import { invoke } from '@tauri-apps/api/core';
import React, { Fragment, useEffect, useState } from 'react';
import { bytes } from '../model';
import { Button, cx, Icon, IconButton } from '../ui';
import { inBin, vaultPart, vaultStuck, vaultText, type VaultDir, type VaultJob, type VaultStatus } from '../vaultText';
import { useBack } from './back';
import type { OwnFolder } from './Own';
import { last, type Start } from './Setup';
import { Sheet } from './Sheet';
import { gap, said, sentences, tr, trn } from '../words';

/** How a folder is kept now. Not how it's meant to be one day. */
export const kept = (f: OwnFolder) => (f.lost ? tr('Files missing') : !f.guard && !f.sealed ? tr('As they are') : f.guard && f.sealed < f.files ? tr('Not all encrypted') : f.originals ? (f.guard === 2 ? tr('Originals still there') : tr('Also encrypted')) : f.guard === 1 && !f.files ? tr('Also encrypted') : tr('Only in Hizou'));
const SHORTEST = 10;

const Secret = ({ label, value, set, auto }: { label: string; value: string; set: (v: string) => void; auto?: boolean }) => (
  <input className="hz-input" type="password" autoComplete="off" autoFocus={auto} placeholder={label} aria-label={label} value={value} onChange={(e) => set(e.target.value)} />
);

/** The three choices for one folder. */
export function Keep({ folder: f, free, left, busy, choose, take, onClose, hidden, hide }: { /** Only shows with the PIN. */ hidden: boolean; hide: () => void; folder: OwnFolder; free: number | null; /** Opens what an earlier Hizou left, if there is something. */ left: (() => void) | null; busy: boolean; choose: (guard: number) => void; take: () => void; onClose: () => void }) {
  const [to, setTo] = useState(f.guard), gone = f.sealed - f.originals, room = f.files ? f.bytes * (1 - f.sealed / f.files) : 0;
  const ways: Array<[string, string]> = [
    [tr('Leave them as they are'), tr('Hizou only shows them.')],
    [tr('Add an encrypted copy'), tr('Your files stay where they are, and Hizou keeps an encrypted copy of each. That takes about {size} more.', { size: bytes(f.bytes) })],
    [tr('Keep them only in Hizou'), tr("Encrypted, with the originals removed. After that, other apps and the gallery can't open them.")],
  ];
  const back = to === 0 && f.sealed > 0, stuck = to === 1 && gone > 0;
  const note = stuck ? trn('{n} originals are gone already. Choose “{first}” first to put everything back.', gone, { first: ways[0][0] })
    : to === f.guard ? '' : back ? tr('Every file goes back to where it was, and is checked there before its encrypted copy goes.')
    : to === 2 ? tr('This happens in two steps. First everything is encrypted, and each copy is read back and checked. Then you decide when the originals go, with your password.')
    : to === 1 ? tr('Nothing happens to your files. Each copy is read back and checked.') : '';
  return (
    <Sheet title={last(f.path)} onClose={onClose}>{(close) => <div className="ph-ask">
      <div className="ph-ways" role="radiogroup" aria-label={tr('How {path} is kept', { path: last(f.path) })}>{ways.map(([name, text], i) => (
        <button key={i} type="button" role="radio" aria-checked={to === i} className={cx(to === i && 'on')} onClick={() => setTo(i)}><span><b>{name}</b>{text}</span><i /></button>))}</div>
      {note && <p>{note}</p>}
      {to > f.guard && free != null && room > free && <p className="hz-wrong">{sentences(tr("There's {size} free, which isn't enough for all of it. It stops when it's full.", { size: bytes(free) }), to === 2 && tr("Then you can remove the originals of what's done, and go on."))}</p>}
      {to > f.guard && left && <><p><b>{tr('An earlier Hizou on this phone left encrypted files.')}</b>{gap()}{tr('If you still know their password, open them first, and the new ones go with them. If not, Hizou makes a second folder and leaves that one alone.')}</p><Button icon="lock" onClick={() => { left(); close(); }}>{tr('Open them first')}</Button></>}
      <Button variant="primary" disabled={busy || stuck || to === f.guard} onClick={() => { choose(to); close(); }}>{busy ? tr('Wait until Hizou is done') : to === f.guard ? tr('This is how it is now') : back ? tr('Put everything back') : to === 2 ? tr('Encrypt them') : to === 1 ? tr('Add encrypted copies') : tr('Leave them as they are')}</Button>
      <Button icon="lock" onClick={() => { hide(); close(); }}>{hidden ? tr('Show it without the PIN') : tr('Hide it until the PIN is typed')}</Button>
      {f.sealed === 0 && <Button disabled={busy} onClick={() => { take(); close(); }}>{tr('Take this folder out of Hizou')}</Button>}</div>}</Sheet>
  );
}

/** Choosing a password, the recovery key, and the key typed back. `gate`: only for the gates, with nothing encrypted. */
export function Keys({ gate, has, pc, done, cancel }: { gate?: boolean; /** There's a password already. */ has: boolean; /** Could there be a library on a PC that's to be opened first? */ pc: boolean; done: () => void; cancel: () => void }) {
  const [one, setOne] = useState(''), [two, setTwo] = useState(''), [key, setKey] = useState(''), [typed, setTyped] = useState(''), [kept, setKept] = useState(false), [busy, setBusy] = useState(false), [wrong, setWrong] = useState('');
  const short = gate ? 6 : SHORTEST;
  // Nothing is encrypted until the key was typed back. Whoever goes away before that has no password either.
  const leave = () => { if (busy) return; if (key && gate) return done(); invoke('vault_cancel').catch(() => {}); cancel(); };
  useBack(kept && !gate ? () => setKept(false) : leave);
  const run = async (work: () => Promise<void>) => { setBusy(true); setWrong(''); try { await work(); } catch (e) { setWrong(said(e)); } setBusy(false); };
  const begin = (e: React.FormEvent) => {
    e.preventDefault();
    if (busy || !one) return;
    if (!has && one.length < short) return setWrong(tr('Use at least {short} characters.', { short }));
    if (!has && one !== two) return setWrong(tr("The two aren't the same."));
    run(async () => {
      // For the encryption, the password is only set together with the key, once that was typed back.
      setKey((gate ? await invoke<string | null>('phone_password', { old: '', new: one }) : await invoke<string>('vault_begin', { password: one })) ?? '');
    });
  };
  if (!key) return (
    <div className="ph-setup"><form className="ph-setup-in" onSubmit={begin}><IconButton icon="back" label={tr('Back')} onClick={leave} /><i className="ph-sign" lang="ja">鍵</i>
      <h1>{has ? tr('Your password') : tr('Choose a password')}</h1>
      <p>{gate ? tr('It keeps the gates shut until you type it. Your files stay as they are.') : has ? tr('It will lock the library, every cover, and the folders you choose. Type it once more to begin.') : tr('It opens the gates, and it locks everything behind them: the library, every cover, and the folders you choose.')}</p>
      {pc && !gate && <p><b>{tr('Do you also use Hizou on a PC, with Maximum security?')}</b>{gap()}{tr('Then open that library here first, in the settings. After that, one password opens both.')}</p>}
      <Secret auto label={tr('Password')} value={one} set={(v) => { setOne(v); setWrong(''); }} />{!has && <Secret label={tr('The same again')} value={two} set={(v) => { setTwo(v); setWrong(''); }} />}
      <Button variant="primary" type="submit" disabled={busy || !one || (!has && !two)}>{busy ? tr('One moment…') : tr('Go on')}</Button><p role="alert" className="hz-wrong">{wrong}</p></form></div>
  );
  if (!kept) return (
    <div className="ph-setup"><div className="ph-setup-in"><h1>{tr('Your recovery key')}</h1>
      <p>{tr('This opens everything if you ever forget the password. Write it down on paper now, or put it in a password manager.')}</p><p className="hz-recovery">{key}</p>
      {!gate && <p><b>{tr('If you lose the password and this key, your encrypted files are gone for good.')}</b>{gap()}{tr('Nobody can open them then, not even the people who made Hizou.')}</p>}
      <Button variant="primary" onClick={() => (gate ? done() : setKept(true))}>{tr("I've written it down")}</Button>{!gate && <Button onClick={leave}>{tr("Don't encrypt anything")}</Button>}</div></div>
  );
  return (
    <div className="ph-setup"><form className="ph-setup-in" onSubmit={(e) => { e.preventDefault(); if (!busy) run(async () => { await invoke('vault_confirm', { recovery: typed }); done(); }); }}><h1>{tr('Type it back')}</h1>
      <p>{tr("From where you wrote it down, so you know it's right. Capitals and dashes don't matter.")}</p>
      <input className="hz-input" autoFocus autoComplete="off" autoCapitalize="characters" spellCheck={false} aria-label={tr('Recovery key')} value={typed} onChange={(e) => { setTyped(e.target.value); setWrong(''); }} />
      <Button variant="primary" type="submit" disabled={busy || typed.length < 24}>{busy ? tr('Encrypting your library…') : tr('Turn on encryption')}</Button><Button disabled={busy} onClick={() => setKept(false)}>{tr('Show it again')}</Button><p role="alert" className="hz-wrong">{wrong}</p></form></div>
  );
}

/** Before the first file goes in: a password, and where the encrypted files go. */
export function Ready({ start, has, skip, done, open, cancel, say }: { start: Start; /** There's a password already. */ has: boolean; /** What an earlier Hizou left was asked about already. */ skip?: boolean; done: () => void; /** Opens that first. */ open: () => void; cancel: () => void; say: (t: unknown) => void }) {
  const [step, setStep] = useState<'' | 'keys' | 'left' | 'where'>('');
  const on = async (place?: string, wait = false, asked = !!skip) => {
    try {
      // Turning it on encrypts the library itself first.
      for (let i = 0; wait && i < 600 && (await invoke<VaultStatus>('vault_status')).running; i++) await new Promise((r) => setTimeout(r, 200));
      const s = await invoke<VaultStatus>('vault_status');
      if (!s.on) return setStep('keys');
      if (s.dirs.some((d) => d.now)) return done();
      if (start.left && !asked) return setStep('left');
      const at = place ?? (start.places.length === 1 ? start.places[0].path : null);
      if (!at) return setStep('where');
      await invoke('phone_vault', { place: at });
      done();
    } catch (e) { say(e); cancel(); }
  };
  useEffect(() => { on(); }, []);
  if (step === 'keys') return <Keys has={has} pc={!start.from} cancel={cancel} done={() => { setStep(''); on(undefined, true); }} />;
  if (step === 'where') return <Where start={start} cancel={cancel} choose={(p) => { setStep(''); on(p, false, true); }} />;
  if (step === 'left') return (
    <div className="ph-setup"><div className="ph-setup-in"><IconButton icon="back" label={tr('Back')} onClick={cancel} /><i className="ph-sign" lang="ja">蔵</i><h1>{tr('There are encrypted files from before')}</h1>
      <p>{tr('An earlier Hizou on this phone left them. If you still know their password, open them first, and the new ones go with them. If not, Hizou makes a second folder and leaves that one alone.')}</p>
      <Button variant="primary" onClick={open}>{tr('Open them first')}</Button><Button onClick={() => { setStep(''); on(undefined, false, true); }}>{tr('Make a second folder')}</Button></div></div>
  );
  return <div className="hz-none"><p role="status">{tr('One moment…')}</p></div>;
}

/** Opening with a fingerprint, next to the password. */
export function FingerSheet({ done, onClose }: { done: () => void; onClose: () => void }) {
  const [password, setPassword] = useState(''), [busy, setBusy] = useState(false), [wrong, setWrong] = useState('');
  const go = (close: () => void) => { if (busy || !password) return; setBusy(true); setWrong(''); invoke('finger_set', { password }).then(() => { done(); close(); }, (e) => { setWrong(said(e ?? '')); setBusy(false); }); };
  return (
    <Sheet title={tr('Open with a fingerprint')} onClose={onClose}>{(close) => <form className="ph-ask" onSubmit={(e) => { e.preventDefault(); go(close); }}>
      <p>{tr("Every finger your phone knows can open Hizou then, so also one of somebody else's, if you added it. Adding another finger later turns this off by itself.")}</p>
      <p>{tr('The password always works too. Keep it somewhere safe: a new phone, or Hizou installed again, only opens with that.')}</p>
      <Secret auto label={tr('Your password')} value={password} set={(v) => { setPassword(v); setWrong(''); }} />{wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
      <Button variant="primary" type="submit" disabled={busy || !password}>{busy ? tr('One moment…') : tr('Turn it on')}</Button></form>}</Sheet>
  );
}

/** The PIN that private folders, and hidden ones in the vault, show up with. */
export function PinSheet({ has, say, done, onClose }: { has: boolean; say: (t: unknown) => void; done: () => void; onClose: () => void }) {
  const [old, setOld] = useState(''), [one, setOne] = useState(''), [two, setTwo] = useState(''), [busy, setBusy] = useState(false), [wrong, setWrong] = useState('');
  const set = (pin: string, close: () => void) => { if (busy) return; setBusy(true); setWrong(''); invoke('set_pin', { old, new: pin }).then(() => { say(pin ? tr('Your PIN is set.') : tr('The PIN is off. Every folder shows again.')); done(); close(); }, (e) => { setWrong(said(e)); setBusy(false); }); };
  return (
    <Sheet title={has ? tr('Change the PIN') : tr('Choose a PIN')} onClose={onClose}>{(close) => <form className="ph-ask" onSubmit={(e) => { e.preventDefault(); if (!one || (has && !old)) return; if (one !== two) return setWrong(tr("The two aren't the same.")); set(one, close); }}>
      {!has && <p>{tr("It's one PIN for all hidden folders. Don't forget it: nothing in Hizou can tell you what it was.")}</p>}
      {has && <Secret auto label={tr('PIN now')} value={old} set={(v) => { setOld(v); setWrong(''); }} />}<Secret auto={!has} label={has ? tr('New PIN') : 'PIN'} value={one} set={(v) => { setOne(v); setWrong(''); }} /><Secret label={tr('The same again')} value={two} set={(v) => { setTwo(v); setWrong(''); }} />
      {wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
      <Button variant="primary" type="submit" disabled={busy || !one || !two || (has && !old)}>{has ? tr('Change it') : tr('Set it')}</Button>{has && <Button disabled={busy || !old} onClick={() => set('', close)}>{tr('Take the PIN off')}</Button>}</form>}</Sheet>
  );
}

/** Another password, or none. */
export function Change({ sealed, done, cancel }: { sealed: boolean; done: (news: string) => void; cancel: () => void }) {
  const [old, setOld] = useState(''), [one, setOne] = useState(''), [two, setTwo] = useState(''), [busy, setBusy] = useState(false), [wrong, setWrong] = useState('');
  useBack(() => { if (!busy) cancel(); });
  const set = (next: string, news: string) => { setBusy(true); setWrong(''); invoke('phone_password', { old, new: next }).then(() => done(news), (e) => { setWrong(said(e)); setBusy(false); }); };
  return (
    <div className="ph-setup"><form className="ph-setup-in" onSubmit={(e) => { e.preventDefault(); if (busy || !old || !one) return; if (one !== two) return setWrong(tr("The two new ones aren't the same.")); set(one, tr('The new password works from now on. Your recovery key is still the same.')); }}>
      <IconButton icon="back" label={tr('Back')} onClick={cancel} disabled={busy} /><i className="ph-sign" lang="ja">鍵</i><h1>{tr('Change the password')}</h1>
      <p>{tr("Did somebody copy your encrypted files together with the old password? A new one doesn't help against that.")}</p>
      <Secret auto label={tr('Password now, or your recovery key')} value={old} set={setOld} /><Secret label={tr('New password')} value={one} set={setOne} /><Secret label={tr('The new one again')} value={two} set={setTwo} />
      <Button variant="primary" type="submit" disabled={busy || !old || !one || !two}>{busy ? tr('One moment…') : tr('Change it')}</Button>
      {!sealed && <Button disabled={busy || !old} onClick={() => set('', tr('The gates open without a password now.'))}>{tr('Take the password off')}</Button>}<p role="alert" className="hz-wrong">{wrong}</p></form></div>
  );
}

/** On the phone itself or on the card. */
export function Where({ start, choose, cancel }: { start: Start; choose: (place: string) => void; cancel: () => void }) {
  useBack(cancel);
  return (
    <div className="ph-setup"><div className="ph-setup-in"><IconButton icon="back" label={tr('Back')} onClick={cancel} /><i className="ph-sign" lang="ja">蔵</i><h1>{tr('Where should the encrypted files go?')}</h1>
      <p>{tr('Hizou makes a folder called “Hizou Phone Vault” there.')}</p>
      {start.places.map((p, i) => <button key={p.path} type="button" className="ph-big" onClick={() => choose(p.path)}><Icon name="gate" /><span><b>{p.name}</b>{i === 0 ? tr('The safer choice. Cards break and get lost more easily.') : tr('Leaves more room on the phone.')}{p.free != null && gap() + tr('{size} free.', { size: bytes(p.free) })}</span><Icon name="next" size={18} /></button>)}</div></div>
  );
}

/** The one step that takes something away, so it asks for the password. */
export function Remove({ folders, vault, bin, onClose }: { folders: OwnFolder[]; /** Where the encrypted files are. */ vault: string; /** Does this Android have one? */ bin: boolean; onClose: () => void }) {
  const [password, setPassword] = useState(''), [good, setGood] = useState(!bin), [busy, setBusy] = useState(false), [wrong, setWrong] = useState('');
  const n = folders.reduce((a, f) => a + f.originals, 0);
  return (
    <Sheet title={trn('Remove {n} originals?', n)} tall onClose={onClose}>{(close) => <form className="ph-ask" onSubmit={(e) => { e.preventDefault(); if (!password || busy) return; setBusy(true); setWrong(''); invoke('vault_remove_originals', { password, forGood: good, roots: folders.map((f) => f.id) }).then(close, (x) => { setWrong(said(x)); setBusy(false); }); }}>
      <p>{tr('In {folders}. Hizou compares each file with its encrypted copy once more, and only removes it if the two are exactly the same. After that, only Hizou can open them.', { folders: folders.map((f) => last(f.path)).join(', ') })}</p>
      <div className="ph-ways" role="radiogroup" aria-label={tr('Where they go')}>
        {bin && <button type="button" role="radio" aria-checked={!good} className={cx(!good && 'on')} onClick={() => setGood(false)}><span><b>{tr("Into Android's bin")}</b>{tr('They can still be opened there for 30 days, also by others who have your phone.')}</span><i /></button>}
        <button type="button" role="radio" aria-checked={good} className={cx(good && 'on')} onClick={() => setGood(true)}><span><b>{tr('Delete them for good')}</b>{tr("Makes room at once. This can't be undone.")}</span><i /></button></div>
      <p><b>{tr('Do you use Google Photos, OneDrive or Samsung Cloud?')}</b>{gap()}{tr("They may have their own copies, which Hizou can't see. Removing a photo here can also remove it there.")}</p>
      <p><b>{tr('The encrypted copy is the only one after this.')}</b>{gap()}{tr("If the phone breaks or gets lost, it's gone too. Copy the folder “{folder}” to your PC now and then.", { folder: last(vault) })}</p>
      <Secret label={tr('Your password')} value={password} set={(v) => { setPassword(v); setWrong(''); }} />{wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
      <Button variant="danger" type="submit" disabled={busy || !password}>{good ? tr('Delete the originals') : tr('Move them to the bin')}</Button><Button onClick={close}>{tr('Keep them')}</Button></form>}</Sheet>
  );
}

export const Progress = ({ job }: { job: NonNullable<VaultJob> }) => (
  <div className="ph-work"><p role="status">{vaultText(job)}{job.all > 0 && ` (${tr('{done} of {total}', { done: bytes(job.bytes), total: bytes(job.all) })})`}</p><i><b style={{ width: `${vaultPart(job)}%` }} /></i>
    <Button onClick={() => invoke('vault_stop')}>{tr('Stop')}</Button><p>{tr('It goes on with the screen off and while you use other apps. Swiping Hizou away stops it. You can go on from there next time.')}</p></div>
);

/** The folder with the encrypted files, and looking after it. */
export function Looking({ s, from, busy, run, openBin, again }: { s: VaultStatus; from: string | null; busy: boolean; run: (cmd: string, args?: object) => void; openBin: () => void; again: () => void }) {
  const [off, setOff] = useState(false), [stuck, setStuck] = useState<VaultDir | null>(null), [password, setPassword] = useState(''), [wrong, setWrong] = useState('');
  const own = s.dirs.filter((d) => d.path !== from), single = s.roots.filter((r) => r.safe && r.id > 2 ** 40).reduce((n, r) => n + r.sealed, 0), inside = s.roots.filter((r) => r.id > 2 ** 40).reduce((n, r) => n + r.sealed, 0), old = s.deleted + s.replaced;
  if (!s.on || (!own.length && from)) return null;
  return (
    <section><h2>{tr('Encrypted files')}</h2>
      {own.map((d) => <p key={d.id} className={d.here ? 'hz-path' : 'hz-wrong'}>{d.here ? d.path : tr("The folder with your encrypted files can't be reached: {path}. Is the SD card in?", { path: d.path })}</p>)}
      {own.map((d) => { const w = vaultStuck(d); return w && <Fragment key={d.id}>{w.text && <p className="hz-wrong" role="alert">{w.text}</p>}<Button disabled={busy} onClick={() => { setWrong(''); setStuck(d); }}>{w.button}</Button></Fragment>; })}
      {stuck && <Sheet title={vaultStuck(stuck)!.title} onClose={() => setStuck(null)}>{(close) => <div className="ph-ask">
        <p>{vaultStuck(stuck)!.more}</p>{wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
        <Button variant="primary" onClick={() => invoke('safe_go_on', { id: stuck.id }).then(() => { close(); again(); }, (x) => setWrong(said(x)))}>{vaultStuck(stuck)!.button.replace('…', '')}</Button><Button onClick={close}>{tr('Cancel')}</Button></div>}</Sheet>}
      {own.length > 0 && <p>{tr("Don't change anything in this folder. If Hizou is ever uninstalled, the folder stays, and Hizou opens it again with your password. Favorites, tags and counts don't come back then.")}</p>}
      {!s.keysSure && <p className="hz-wrong" role="alert">{tr('The file vault.key was damaged or changed, so your recovery key may not work any more. Your password does. Put everything back, turn encryption off and on again, and you get new keys.')}</p>}
      {single > 0 && <p>{trn("{n} files are in the vault's own folders, under Folders.", single)}</p>}
      {inside > 0 && <Button disabled={busy} onClick={() => run('vault_check')}>{tr('Check every file')}</Button>}
      {old > 0 && <><p>{sentences(inBin(s), !from && inside === 0 && tr('Encryption can be turned off once the Bin is empty.'))}</p>
        <Button icon="trash" onClick={openBin}>{tr('Open the Bin')}</Button></>}
      {!from && inside + old === 0 && <Button disabled={busy} onClick={() => setOff(true)}>{tr('Turn off encryption')}</Button>}
      {off && <Sheet title={tr('Turn off encryption?')} onClose={() => setOff(false)}>{(close) => <form className="ph-ask" onSubmit={(e) => { e.preventDefault(); invoke('vault_off', { password }).then(close, (x) => setWrong(said(x))); }}>
        <p>{tr('The library and its covers become ordinary files again. The gates stay locked, with what you type here.')}</p><Secret auto label={tr('Your password')} value={password} set={setPassword} />{wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
        <Button variant="danger" type="submit" disabled={!password}>{tr('Turn it off')}</Button><Button onClick={close}>{tr('Keep it on')}</Button></form>}</Sheet>}</section>
  );
}
