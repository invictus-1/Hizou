// Maximum security: encrypting the library and its files (src-tauri/src/secure.rs does the work).
import { invoke } from '@tauri-apps/api/core';
import { open as pickFolder } from '@tauri-apps/plugin-dialog';
import { useCallback, useEffect, useState } from 'react';
import { bytes, dateTime, type Library, type Row } from './model';
import { Button, Dialog } from './ui';
import { inBin, vaultNews, vaultPart, vaultStuck, vaultText, type VaultDir, type VaultDone, type VaultJob, type VaultRoot as Root, type VaultStatus as Status } from './vaultText';
import { trx } from './rich';
import { gap, said, sentences, tr, trn } from './words';

type Say = (t: unknown) => void;
const KEPT = { 0: tr('Ordinary files'), 1: tr('Encrypted copy, originals stay'), 2: tr('Only in Hizou') } as const;

const Secret = ({ label, value, set, auto }: { label: string; value: string; set: (v: string) => void; auto?: boolean }) => (
  <input className="hz-input" type="password" autoComplete="off" autoFocus={auto} placeholder={label} aria-label={label} value={value} onChange={(e) => set(e.target.value)} />
);

/** Turning it on: the password, the recovery key, and the key typed back. Nothing happens before that. */
function TurnOn({ close, done, say }: { close: () => void; done: () => void; say: Say }) {
  const [password, setPassword] = useState(''), [key, setKey] = useState(''), [typed, setTyped] = useState(''), [kept, setKept] = useState(false), [busy, setBusy] = useState(false), [wrong, setWrong] = useState('');
  const run = (cmd: string, args: object, then: (v: any) => void) => { setBusy(true); setWrong(''); invoke<any>(cmd, args as any).then(then, (e) => setWrong(said(e))).finally(() => setBusy(false)); };
  if (!key) return (
    <Dialog title={tr('Turn on encryption')} onClose={close}><form onSubmit={(e) => { e.preventDefault(); if (password && !busy) run('vault_begin', { password }, setKey); }}>
      <p>{tr('Your password will lock the library, every cover, and the folders you choose. Type it once more to begin.')}</p>
      <Secret auto label={tr('Your password')} value={password} set={setPassword} />{wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
      <div className="hz-row"><Button variant="primary" type="submit" disabled={!password || busy}>{busy ? tr('One moment…') : tr('Go on')}</Button><Button onClick={close}>{tr('Cancel')}</Button></div></form></Dialog>
  );
  if (!kept) return (
    <Dialog title={tr('Your new recovery key')} onClose={() => {}}>
      <p>{tr('This opens everything if you ever forget the password. It replaces the one you had. Write it down on paper, or keep it in a password manager.')}</p>
      <p className="hz-recovery">{key}</p>
      <p><b>{tr('If you lose the password and this key, your files are gone for good.')}</b>{gap()}{tr('Nobody can open them then, not even the people who made Hizou.')}</p>
      <div className="hz-row"><Button variant="primary" onClick={() => setKept(true)}>{tr("I've kept it safe")}</Button><Button icon="copy" onClick={() => invoke('copy_secret', { text: key }).then(() => say(tr('Copied. It stays out of the clipboard history.')), say)}>{tr('Copy')}</Button></div></Dialog>
  );
  return (
    <Dialog title={tr('Type it back')} onClose={() => {}}><form onSubmit={(e) => { e.preventDefault(); if (!busy) run('vault_confirm', { recovery: typed }, () => { close(); done(); }); }}>
      <p>{tr("Type the recovery key from where you kept it, so you know it's right. Capitals and dashes don't matter.")}</p>
      <input className="hz-input" autoFocus autoComplete="off" spellCheck={false} aria-label={tr('Recovery key')} value={typed} onChange={(e) => setTyped(e.target.value)} />{wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
      {busy && <p role="status">{tr('Encrypting your library. This can take a minute.')}</p>}
      <div className="hz-row"><Button variant="primary" type="submit" disabled={busy || typed.length < 24}>{busy ? tr('One moment…') : tr('Turn on encryption')}</Button><Button disabled={busy} onClick={() => setKept(false)}>{tr('Show it again')}</Button></div></form></Dialog>
  );
}

function RemoveOriginals({ roots, safe, backUp, close, start }: { roots: Root[]; safe: boolean; backUp: () => void; close: () => void; start: (args: object) => Promise<unknown> }) {
  const [password, setPassword] = useState(''), [good, setGood] = useState(false), [wrong, setWrong] = useState(''), [busy, setBusy] = useState(false);
  return (
    <Dialog title={trn('Remove {n} originals?', roots.reduce((n, r) => n + r.originals, 0))} onClose={close}><form onSubmit={(e) => { e.preventDefault(); if (!password || busy) return; setBusy(true); start({ password, forGood: good }).then(close, (x) => { setWrong(said(x)); setBusy(false); }); }}>
      {roots.map((r) => <p key={r.id} className="hz-path">{r.path}</p>)}
      <p>{tr('Hizou compares each file with its encrypted copy once more and only removes it if the two are exactly the same. After that, only Hizou can open them. Other files in these folders stay.')}</p>
      <label className="hz-check hz-flush"><input type="radio" name="how" checked={!good} onChange={() => setGood(false)} />{tr('Put them in the Recycle Bin')}</label>
      <label className="hz-check hz-flush"><input type="radio" name="how" checked={good} onChange={() => setGood(true)} />{tr('Delete them for good')}</label>
      <p>{good ? tr("This can't be undone.") : tr('They can still be opened there until you empty it.')}</p>
      {!safe && <p role="alert"><b>{tr('There is no backup of the vault that has all of these.')}</b>{gap()}{tr('Without one, a broken drive takes the only copy along.')} <Button variant="ghost" onClick={() => { close(); backUp(); }}>{tr('Back up first…')}</Button></p>}
      <Secret label={tr('Your password')} value={password} set={setPassword} />{wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
      <div className="hz-row"><Button variant="danger" type="submit" disabled={!password || busy}>{tr('Remove originals')}</Button><Button onClick={close}>{tr('Keep them')}</Button></div></form></Dialog>
  );
}

function TurnOff({ close, start }: { close: () => void; start: (args: object) => Promise<unknown> }) {
  const [password, setPassword] = useState(''), [wrong, setWrong] = useState('');
  return (
    <Dialog title={tr('Turn off encryption?')} onClose={close}><form onSubmit={(e) => { e.preventDefault(); if (password) start({ password }).then(close, (x) => setWrong(said(x))); }}>
      <p>{tr('The library and its covers become ordinary files again. Your password stays on the gates.')}</p>
      <Secret auto label={tr('Your password')} value={password} set={setPassword} />{wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
      <div className="hz-row"><Button variant="danger" type="submit" disabled={!password}>{tr('Turn it off')}</Button><Button onClick={close}>{tr('Keep it on')}</Button></div></form></Dialog>
  );
}

/** The Rescue program opens the backup, as on the day it's needed. Nothing is saved. */
function Practise({ s, close, start }: { s: Status; close: () => void; start: (args: object) => Promise<unknown> }) {
  const [password, setPassword] = useState(''), [wrong, setWrong] = useState(''), [busy, setBusy] = useState(false);
  return (
    <Dialog title={tr('Practise a rescue')} onClose={close}><form onSubmit={(e) => { e.preventDefault(); if (!password || busy) return; setBusy(true); setWrong(''); start({ password }).then(close, (x) => { setWrong(said(x)); setBusy(false); }); }}>
      <p>{tr('Hizou has the Rescue program open your backup with nothing but what you type here, and read every file in it. So you know now that it works.')}</p>
      <p className="hz-path">{s.backup}</p>
      <p>{tr("Nothing is saved or changed, and your library isn't touched. A big backup takes a while. Your plays and tags are in the backup too, but this only tries the files.")}</p>
      <Secret auto label={tr('Your password or your recovery key')} value={password} set={setPassword} />{wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
      <div className="hz-row"><Button variant="primary" type="submit" disabled={!password || busy}>{busy ? tr('One moment…') : tr('Begin')}</Button><Button onClick={close}>{tr('Cancel')}</Button></div></form></Dialog>
  );
}

/** A vault folder isn't waited for any longer. */
function GoOn({ d, close, done }: { d: VaultDir; close: () => void; done: () => void }) {
  const w = vaultStuck(d), [wrong, setWrong] = useState(''), [busy, setBusy] = useState(false);
  if (!w) return null;
  const go = () => { setBusy(true); invoke('safe_go_on', { id: d.id }).then(close, (x) => { setWrong(said(x)); setBusy(false); }).finally(done); };
  return (
    <Dialog title={w.title} onClose={close}><p className="hz-path">{d.path}</p><p>{w.more}</p>{wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
      <div className="hz-row"><Button variant="primary" disabled={busy} onClick={go}>{w.button.replace('…', '')}</Button><Button onClick={close}>{tr('Cancel')}</Button></div></Dialog>
  );
}

export function Vault({ lib, job, busy, say, reload, openBin }: { lib: Library; job: VaultJob; busy: boolean; say: Say; reload: () => void; openBin: () => void }) {
  const [s, setS] = useState<Status | null>(null), [open, setOpen] = useState<'' | 'on' | 'remove' | 'off' | 'practise'>(''), [stuck, setStuck] = useState<VaultDir | null>(null);
  const look = useCallback(() => { invoke<Status>('vault_status').then(setS, say); }, []);
  // Looked at again whenever a job begins or ends, or the library changes.
  useEffect(look, [lib, !job]);
  const start = (cmd: string, args: object = {}) => invoke(cmd, args as any).then(look);
  const go = (cmd: string, args: object = {}) => { start(cmd, args).catch(say); };
  const folder = async (title: string) => { const d = await pickFolder({ directory: true, title }); return typeof d === 'string' ? d : null; };
  const reminder = <p>{tr('Press F9 to hide the library when you step away. Encryption keys stay in memory until you close Hizou.')}{gap()}{lib.hasGate ? tr('Before sleep or hibernation, choose “Close and lock”: it waits until everything has a safe end.') : tr('Close it before sleep or hibernation.')}</p>;
  if (!lib.hasGate) return <section id="vault"><h2>{tr('Maximum security')}</h2>{reminder}<p>{tr('Hizou can encrypt your library and your files, so that only Hizou can open them and only with your password. Set a password on the gates first.')}</p></section>;
  if (!s) return null;
  if (!s.on) return (
    <section id="vault"><h2>{tr('Maximum security')}</h2>
      {reminder}
      <p>{tr("Encrypts your library with your password (256-bit AES), so nobody can read it by looking in Hizou's folder. Then you choose for each of your folders: leave it as it is, add an encrypted copy, or keep it only in Hizou, with the originals removed. Nothing is encrypted or removed until you press the button for it.")}</p>
      <div className="hz-row"><Button icon="lock" disabled={busy || !!job} onClick={() => setOpen('on')}>{tr('Turn on encryption…')}</Button></div>
      {open === 'on' && <TurnOn close={() => setOpen('')} done={() => { reload(); look(); }} say={say} />}</section>
  );
  const now = s.dirs.find((d) => d.now), roots = s.roots.filter((r) => !r.safe), guarded = roots.filter((r) => r.guard > 0), own = s.roots.filter((r) => r.safe).reduce((n, r) => n + r.sealed, 0);
  const left = guarded.reduce((n, r) => n + r.files - r.sealed, 0), room = guarded.reduce((n, r) => n + r.bytes - r.sealedBytes, 0);
  const extra = guarded.filter((r) => r.guard === 2 && r.originals > 0), inside = s.roots.reduce((n, r) => n + r.sealed, 0);
  const run = job ?? s.running, idle = !run;
  const backUp = async () => { const p = await folder(tr('Where should the backup go? Best on another drive.')); if (p) go('vault_backup', { to: p }); };
  return (
    <section id="vault"><h2>{tr('Maximum security')}</h2>
      {reminder}
      <p>{tr('Encryption is on. Without your password or your recovery key, nobody can read your library or the files below.')}</p>
      {s.dirs.filter((d) => !d.here).map((d) => <p key={d.id} className="hz-wrong" role="alert">{tr("The vault folder can't be reached: {path}.", { path: d.path })} <Button variant="ghost" onClick={async () => { const p = await folder(tr('Where is the vault folder now?')); if (p) go('vault_folder', { path: p, id: d.id }); }}>{tr('Find it…')}</Button></p>)}
      {s.dirs.map((d) => { const w = vaultStuck(d); return w && <p key={d.id} className="hz-wrong" role="alert">{w.text || d.path} <Button variant="ghost" disabled={!idle} onClick={() => setStuck(d)}>{w.button}</Button></p>; })}
      {stuck && <GoOn d={stuck} close={() => setStuck(null)} done={() => { reload(); look(); }} />}
      {!s.keysSure && <p className="hz-wrong" role="alert">{tr('The file vault.key was damaged or changed, so your recovery key may not work any more. Your password does. Put everything back, turn encryption off and on again, and you get new keys.')}</p>}
      <h3>{tr('Where encrypted files go')}</h3>
      <div className="hz-row">{now && <span className="hz-path">{now.path}</span>}<Button disabled={!idle} onClick={async () => { const p = await folder(tr('Where should the encrypted files go?')); if (p) go('vault_folder', { path: p }); }}>{now ? tr('Use another folder') : tr('Choose a folder…')}</Button></div>
      {now?.free != null && <p>{tr('{size} free.', { size: bytes(now.free) })}{left > 0 && room > now.free && <>{gap()}{trx("Encrypting everything below takes {size}. It stops when there's no more room. Then you can remove the originals of what's done, and go on.", { size: <b>{bytes(room)}</b> })}</>}</p>}
      {now && <><h3>{tr('How each folder is kept')}</h3>
        <table className="hz-roots hz-vault"><thead><tr><th>{tr('Folder')}</th><th>{tr('Kept as')}</th><th>{tr('Encrypted')}</th><th /></tr></thead><tbody>{roots.map((r) => (
          <tr key={r.id}><td className="hz-path">{r.path}</td>
            <td><select aria-label={tr('How {path} is kept', { path: r.path })} value={r.guard} disabled={!idle} onChange={(e) => go('vault_guard', { root: r.id, guard: +e.target.value })}>{Object.entries(KEPT).map(([k, v]) => <option key={k} value={k}>{v}</option>)}</select></td>
            <td>{r.guard || r.sealed ? tr('{done} of {total}', { done: r.sealed, total: r.files }) : ''}</td>
            <td>{r.sealed > 0 && <Button variant="ghost" disabled={!idle} title={tr('Every file goes back to where it was, as an ordinary file')} onClick={() => go('vault_put_back', { root: r.id })}>{tr('Put back')}</Button>}</td></tr>))}</tbody></table>
        <p>{own > 0 ? trn("{n} files are in the vault's own folders, which are under Folders.", own) : tr('You can also move single files into the vault: select them, then choose “To the vault”.')}</p></>}
      {run ? <div className="hz-vault-run" role="status"><span>{vaultText(run)}{run.all > 0 && ` (${tr('{done} of {total}', { done: bytes(run.bytes), total: bytes(run.all) })})`}</span><i style={{ width: `${vaultPart(run)}%` }} /><Button onClick={() => invoke('vault_stop')}>{tr('Stop')}</Button></div>
        : now && guarded.length > 0 && <div className="hz-row">
          <Button variant="primary" icon="lock" disabled={!left || !now.here} onClick={() => go('vault_encrypt')}>{left ? trn('Begin encrypting {n} files', left) : tr('Everything is encrypted')}</Button>
          {extra.length > 0 && <Button variant="danger" icon="trash" onClick={() => setOpen('remove')}>{trn('Remove {n} originals…', extra.reduce((n, r) => n + r.originals, 0))}</Button>}</div>}
      {(left > 0 || run) && <p>{sentences(tr('You can keep using Hizou meanwhile, stop any time, or close it: once begun, it goes on the next time.'), s.waiting > 0 && trn('{n} files still need their cover made first, which happens by itself.', s.waiting), s.untagged > 0 && trn("{n} files aren't tagged yet. Once the originals are removed they can't be tagged by itself any more, so let that finish first.", s.untagged))}</p>}
      {inside > 0 && <><h3>{tr('Keeping it safe')}</h3>
        <p>{tr('The vault is one copy like any other, so a broken drive still takes it along. A backup on another drive stays encrypted too.')}{gap()}{s.backupAt ? trx('Last backed up {when} to {where}.', { when: dateTime(s.backupAt), where: <span className="hz-path">{s.backup}</span> }) : <b>{tr('There is no backup yet.')}</b>}{s.checked ? gap() + tr('Last checked {when}.', { when: dateTime(s.checked) }) : ''}</p>
        <div className="hz-row">{s.backup && <Button disabled={!idle} onClick={() => go('vault_backup', { to: s.backup })}>{tr('Back up now')}</Button>}
          <Button disabled={!idle} onClick={backUp}>{s.backup ? tr('Back up somewhere else…') : tr('Back up the vault…')}</Button>
          <Button disabled={!idle} title={tr("Reads every encrypted file and makes sure it's whole. Damaged ones come back from the backup.")} onClick={() => go('vault_check')}>{tr('Check every file')}</Button>
          {s.backup && <Button disabled={!idle} title={tr('Tries whether the backup really opens without Hizou')} onClick={() => setOpen('practise')}>{tr('Practise a rescue…')}</Button>}</div></>}
      {s.deleted + s.replaced > 0 && <div className="hz-row"><span>{inBin(s)}</span>
        <Button icon="trash" onClick={openBin}>{tr('Open the Bin')}</Button></div>}
      <div className="hz-row"><Button variant="ghost" disabled={!idle || busy || inside + s.deleted + s.replaced > 0} onClick={() => setOpen('off')}>{tr('Turn off encryption…')}</Button>{inside + s.deleted + s.replaced > 0 && <span>{own > 0 ? (s.deleted + s.replaced > 0 ? tr("Put every folder back first, take the files out of the vault's own folders, and empty the bin.") : tr("Put every folder back first, and take the files out of the vault's own folders.")) : s.deleted + s.replaced > 0 ? tr('Put every folder back first, and empty the bin.') : tr('Put every folder back first.')}</span>}</div>
      <p>{tr('If Hizou itself ever stops working, the program "Hizou Rescue" in the vault folder gets your files out without it, with the password or the recovery key. If the program there was changed, Hizou puts its own back when it opens.')}</p>
      {open === 'practise' && <Practise s={s} close={() => setOpen('')} start={(a) => start('vault_practise', a)} />}
      {open === 'remove' && <RemoveOriginals roots={extra} safe={s.backedUp} backUp={backUp} close={() => setOpen('')} start={(a) => start('vault_remove_originals', { ...a, roots: extra.map((r) => r.id) })} />}
      {open === 'off' && <TurnOff close={() => setOpen('')} start={(a) => start('vault_off', a)} />}</section>
  );
}

/** Ordinary copies of encrypted files, in a folder you choose. */
export async function saveCopies(rows: Row[], say: Say) {
  const to = await pickFolder({ directory: true, title: rows.length === 1 ? tr('Where should the copy go?') : tr('Where should the copies go?') });
  if (typeof to === 'string') invoke('vault_export', { files: rows.map((r) => r.id), to }).catch(say);
}

/** The ones that couldn't be done, with why. */
export function VaultTrouble({ done, close }: { done: VaultDone; close: () => void }) {
  return (
    <Dialog title={trn("{n} files couldn't be done", done.sum!.failed)} onClose={close}>
      <p>{sentences(vaultNews(done), tr('Nothing happened to these:'))}</p>
      <div className="hz-trouble">{done.sum!.why.map((w) => <p key={w} className="hz-path">{w}</p>)}{done.sum!.failed > done.sum!.why.length && <p>{tr('and {n} more', { n: done.sum!.failed - done.sum!.why.length })}</p>}</div>
      <div className="hz-row"><Button variant="primary" onClick={close}>{tr('OK')}</Button></div></Dialog>
  );
}
