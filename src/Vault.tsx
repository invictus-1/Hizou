// Maximum security: encrypting the library and its files (src-tauri/src/secure.rs does the work).
import { invoke } from '@tauri-apps/api/core';
import { open as pickFolder } from '@tauri-apps/plugin-dialog';
import { useCallback, useEffect, useState } from 'react';
import { bytes, dateTime, many, type Library, type Row } from './model';
import { Button, Dialog } from './ui';
import { vaultNews, vaultPart, vaultStuck, vaultText, type VaultDir, type VaultDone, type VaultJob, type VaultRoot as Root, type VaultStatus as Status } from './vaultText';

type Say = (t: unknown) => void;
const KEPT = { 0: 'Ordinary files', 1: 'Encrypted copy, originals stay', 2: 'Only in Hizou' } as const;

const Secret = ({ label, value, set, auto }: { label: string; value: string; set: (v: string) => void; auto?: boolean }) => (
  <input className="hz-input" type="password" autoComplete="off" autoFocus={auto} placeholder={label} aria-label={label} value={value} onChange={(e) => set(e.target.value)} />
);

/** Turning it on: the password, the recovery key, and the key typed back. Nothing happens before that. */
function TurnOn({ close, done, say }: { close: () => void; done: () => void; say: Say }) {
  const [password, setPassword] = useState(''), [key, setKey] = useState(''), [typed, setTyped] = useState(''), [kept, setKept] = useState(false), [busy, setBusy] = useState(false), [wrong, setWrong] = useState('');
  const run = (cmd: string, args: object, then: (v: any) => void) => { setBusy(true); setWrong(''); invoke<any>(cmd, args as any).then(then, (e) => setWrong(String(e))).finally(() => setBusy(false)); };
  if (!key) return (
    <Dialog title="Turn on encryption" onClose={close}><form onSubmit={(e) => { e.preventDefault(); if (password && !busy) run('vault_begin', { password }, setKey); }}>
      <p>Your password will lock the library, every cover, and the folders you choose. Type it once more to begin.</p>
      <Secret auto label="Your password" value={password} set={setPassword} />{wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
      <div className="hz-row"><Button variant="primary" type="submit" disabled={!password || busy}>{busy ? 'One moment…' : 'Go on'}</Button><Button onClick={close}>Cancel</Button></div></form></Dialog>
  );
  if (!kept) return (
    <Dialog title="Your new recovery key" onClose={() => {}}>
      <p>This opens everything if you ever forget the password. It replaces the one you had. Write it down on paper, or keep it in a password manager.</p>
      <p className="hz-recovery">{key}</p>
      <p><b>If you lose the password and this key, your files are gone for good.</b> Nobody can open them then, not even the people who made Hizou.</p>
      <div className="hz-row"><Button variant="primary" onClick={() => setKept(true)}>I've kept it safe</Button><Button icon="copy" onClick={() => invoke('copy_secret', { text: key }).then(() => say('Copied. It stays out of the clipboard history.'), say)}>Copy</Button></div></Dialog>
  );
  return (
    <Dialog title="Type it back" onClose={() => {}}><form onSubmit={(e) => { e.preventDefault(); if (!busy) run('vault_confirm', { recovery: typed }, () => { close(); done(); }); }}>
      <p>Type the recovery key from where you kept it, so you know it's right. Capitals and dashes don't matter.</p>
      <input className="hz-input" autoFocus autoComplete="off" spellCheck={false} aria-label="Recovery key" value={typed} onChange={(e) => setTyped(e.target.value)} />{wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
      {busy && <p role="status">Encrypting your library. This can take a minute.</p>}
      <div className="hz-row"><Button variant="primary" type="submit" disabled={busy || typed.length < 24}>{busy ? 'One moment…' : 'Turn on encryption'}</Button><Button disabled={busy} onClick={() => setKept(false)}>Show it again</Button></div></form></Dialog>
  );
}

function RemoveOriginals({ roots, safe, backUp, close, start }: { roots: Root[]; safe: boolean; backUp: () => void; close: () => void; start: (args: object) => Promise<unknown> }) {
  const [password, setPassword] = useState(''), [good, setGood] = useState(false), [wrong, setWrong] = useState(''), [busy, setBusy] = useState(false);
  return (
    <Dialog title={`Remove ${many(roots.reduce((n, r) => n + r.originals, 0), 'original')}?`} onClose={close}><form onSubmit={(e) => { e.preventDefault(); if (!password || busy) return; setBusy(true); start({ password, forGood: good }).then(close, (x) => { setWrong(String(x)); setBusy(false); }); }}>
      {roots.map((r) => <p key={r.id} className="hz-path">{r.path}</p>)}
      <p>Hizou compares each file with its encrypted copy once more and only removes it if the two are exactly the same. After that, only Hizou can open them. Other files in these folders stay.</p>
      <label className="hz-check hz-flush"><input type="radio" name="how" checked={!good} onChange={() => setGood(false)} />Put them in the Recycle Bin</label>
      <label className="hz-check hz-flush"><input type="radio" name="how" checked={good} onChange={() => setGood(true)} />Delete them for good</label>
      <p>{good ? 'This can\'t be undone.' : 'They can still be opened there until you empty it.'}</p>
      {!safe && <p role="alert"><b>There is no backup of the vault that has all of these.</b> Without one, a broken drive takes the only copy along. <Button variant="ghost" onClick={() => { close(); backUp(); }}>Back up first…</Button></p>}
      <Secret label="Your password" value={password} set={setPassword} />{wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
      <div className="hz-row"><Button variant="danger" type="submit" disabled={!password || busy}>Remove originals</Button><Button onClick={close}>Keep them</Button></div></form></Dialog>
  );
}

function TurnOff({ close, start }: { close: () => void; start: (args: object) => Promise<unknown> }) {
  const [password, setPassword] = useState(''), [wrong, setWrong] = useState('');
  return (
    <Dialog title="Turn off encryption?" onClose={close}><form onSubmit={(e) => { e.preventDefault(); if (password) start({ password }).then(close, (x) => setWrong(String(x))); }}>
      <p>The library and its covers become ordinary files again. Your password stays on the gates.</p>
      <Secret auto label="Your password" value={password} set={setPassword} />{wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
      <div className="hz-row"><Button variant="danger" type="submit" disabled={!password}>Turn it off</Button><Button onClick={close}>Keep it on</Button></div></form></Dialog>
  );
}

/** The Rescue program opens the backup, as on the day it's needed. Nothing is saved. */
function Practise({ s, close, start }: { s: Status; close: () => void; start: (args: object) => Promise<unknown> }) {
  const [password, setPassword] = useState(''), [wrong, setWrong] = useState(''), [busy, setBusy] = useState(false);
  return (
    <Dialog title="Practise a rescue" onClose={close}><form onSubmit={(e) => { e.preventDefault(); if (!password || busy) return; setBusy(true); setWrong(''); start({ password }).then(close, (x) => { setWrong(String(x)); setBusy(false); }); }}>
      <p>Hizou has the Rescue program open your backup with nothing but what you type here, and read every file in it. So you know now that it works.</p>
      <p className="hz-path">{s.backup}</p>
      <p>Nothing is saved or changed, and your library isn't touched. A big backup takes a while. Your plays and tags are in the backup too, but this only tries the files.</p>
      <Secret auto label="Your password or your recovery key" value={password} set={setPassword} />{wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
      <div className="hz-row"><Button variant="primary" type="submit" disabled={!password || busy}>{busy ? 'One moment…' : 'Begin'}</Button><Button onClick={close}>Cancel</Button></div></form></Dialog>
  );
}

/** A vault folder isn't waited for any longer. */
function GoOn({ d, close, done }: { d: VaultDir; close: () => void; done: () => void }) {
  const w = vaultStuck(d), [wrong, setWrong] = useState(''), [busy, setBusy] = useState(false);
  if (!w) return null;
  const go = () => { setBusy(true); invoke('safe_go_on', { id: d.id }).then(close, (x) => { setWrong(String(x)); setBusy(false); }).finally(done); };
  return (
    <Dialog title={w.title} onClose={close}><p className="hz-path">{d.path}</p><p>{w.more}</p>{wrong && <p role="alert" className="hz-wrong">{wrong}</p>}
      <div className="hz-row"><Button variant="primary" disabled={busy} onClick={go}>{w.button.replace('…', '')}</Button><Button onClick={close}>Cancel</Button></div></Dialog>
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
  const reminder = <p>Press F9 to hide the library when you step away. Encryption keys stay in memory until you close Hizou. {lib.hasGate ? 'Before sleep or hibernation, choose “Close and lock”: it waits until everything has a safe end.' : 'Close it before sleep or hibernation.'}</p>;
  if (!lib.hasGate) return <section id="vault"><h2>Maximum security</h2>{reminder}<p>Hizou can encrypt your library and your files, so that only Hizou can open them and only with your password. Set a password on the gates first.</p></section>;
  if (!s) return null;
  if (!s.on) return (
    <section id="vault"><h2>Maximum security</h2>
      {reminder}
      <p>Encrypts your library with your password (256-bit AES), so nobody can read it by looking in Hizou's folder. Then you choose for each of your folders: leave it as it is, add an encrypted copy, or keep it only in Hizou, with the originals removed. Nothing is encrypted or removed until you press the button for it.</p>
      <div className="hz-row"><Button icon="lock" disabled={busy || !!job} onClick={() => setOpen('on')}>Turn on encryption…</Button></div>
      {open === 'on' && <TurnOn close={() => setOpen('')} done={() => { reload(); look(); }} say={say} />}</section>
  );
  const now = s.dirs.find((d) => d.now), roots = s.roots.filter((r) => !r.safe), guarded = roots.filter((r) => r.guard > 0), own = s.roots.filter((r) => r.safe).reduce((n, r) => n + r.sealed, 0);
  const left = guarded.reduce((n, r) => n + r.files - r.sealed, 0), room = guarded.reduce((n, r) => n + r.bytes - r.sealedBytes, 0);
  const extra = guarded.filter((r) => r.guard === 2 && r.originals > 0), inside = s.roots.reduce((n, r) => n + r.sealed, 0);
  const run = job ?? s.running, idle = !run;
  const backUp = async () => { const p = await folder('Where should the backup go? Best on another drive.'); if (p) go('vault_backup', { to: p }); };
  return (
    <section id="vault"><h2>Maximum security</h2>
      {reminder}
      <p>Encryption is on. Without your password or your recovery key, nobody can read your library or the files below.</p>
      {s.dirs.filter((d) => !d.here).map((d) => <p key={d.id} className="hz-wrong" role="alert">The vault folder can't be reached: {d.path}. <Button variant="ghost" onClick={async () => { const p = await folder('Where is the vault folder now?'); if (p) go('vault_folder', { path: p, id: d.id }); }}>Find it…</Button></p>)}
      {s.dirs.map((d) => { const w = vaultStuck(d); return w && <p key={d.id} className="hz-wrong" role="alert">{w.text || d.path} <Button variant="ghost" disabled={!idle} onClick={() => setStuck(d)}>{w.button}</Button></p>; })}
      {stuck && <GoOn d={stuck} close={() => setStuck(null)} done={() => { reload(); look(); }} />}
      {!s.keysSure && <p className="hz-wrong" role="alert">The file vault.key was damaged or changed, so your recovery key may not work any more. Your password does. Put everything back, turn encryption off and on again, and you get new keys.</p>}
      <h3>Where encrypted files go</h3>
      <div className="hz-row">{now && <span className="hz-path">{now.path}</span>}<Button disabled={!idle} onClick={async () => { const p = await folder('Where should the encrypted files go?'); if (p) go('vault_folder', { path: p }); }}>{now ? 'Use another folder' : 'Choose a folder…'}</Button></div>
      {now?.free != null && <p>{bytes(now.free)} free.{left > 0 && room > now.free && <> Encrypting everything below takes <b>{bytes(room)}</b>. It stops when there's no more room. Then you can remove the originals of what's done, and go on.</>}</p>}
      {now && <><h3>How each folder is kept</h3>
        <table className="hz-roots hz-vault"><thead><tr><th>Folder</th><th>Kept as</th><th>Encrypted</th><th /></tr></thead><tbody>{roots.map((r) => (
          <tr key={r.id}><td className="hz-path">{r.path}</td>
            <td><select aria-label={`How ${r.path} is kept`} value={r.guard} disabled={!idle} onChange={(e) => go('vault_guard', { root: r.id, guard: +e.target.value })}>{Object.entries(KEPT).map(([k, v]) => <option key={k} value={k}>{v}</option>)}</select></td>
            <td>{r.guard || r.sealed ? `${r.sealed.toLocaleString()} of ${r.files.toLocaleString()}` : ''}</td>
            <td>{r.sealed > 0 && <Button variant="ghost" disabled={!idle} title="Every file goes back to where it was, as an ordinary file" onClick={() => go('vault_put_back', { root: r.id })}>Put back</Button>}</td></tr>))}</tbody></table>
        <p>{own > 0 ? `${many(own, 'file')} ${own === 1 ? 'is' : 'are'} in the vault's own folders, which are under Folders.` : 'You can also move single files into the vault: select them, then choose “To the vault”.'}</p></>}
      {run ? <div className="hz-vault-run" role="status"><span>{vaultText(run)}{run.all > 0 && ` (${bytes(run.bytes)} of ${bytes(run.all)})`}</span><i style={{ width: `${vaultPart(run)}%` }} /><Button onClick={() => invoke('vault_stop')}>Stop</Button></div>
        : now && guarded.length > 0 && <div className="hz-row">
          <Button variant="primary" icon="lock" disabled={!left || !now.here} onClick={() => go('vault_encrypt')}>{left ? `Begin encrypting ${many(left, 'file')}` : 'Everything is encrypted'}</Button>
          {extra.length > 0 && <Button variant="danger" icon="trash" onClick={() => setOpen('remove')}>Remove {many(extra.reduce((n, r) => n + r.originals, 0), 'original')}…</Button>}</div>}
      {(left > 0 || run) && <p>You can keep using Hizou meanwhile, stop any time, or close it: once begun, it goes on the next time. {s.waiting > 0 && `${many(s.waiting, 'file')} still ${s.waiting === 1 ? 'needs its' : 'need their'} cover made first, which happens by itself. `}{s.untagged > 0 && `${many(s.untagged, 'file')} ${s.untagged === 1 ? "isn't" : "aren't"} tagged yet. Once the originals are removed ${s.untagged === 1 ? 'it' : 'they'} can't be tagged by itself any more, so let that finish first.`}</p>}
      {inside > 0 && <><h3>Keeping it safe</h3>
        <p>The vault is one copy like any other, so a broken drive still takes it along. A backup on another drive stays encrypted too. {s.backupAt ? <>Last backed up {dateTime(s.backupAt)} to <span className="hz-path">{s.backup}</span>.</> : <b>There is no backup yet.</b>} {s.checked ? `Last checked ${dateTime(s.checked)}.` : ''}</p>
        <div className="hz-row">{s.backup && <Button disabled={!idle} onClick={() => go('vault_backup', { to: s.backup })}>Back up now</Button>}
          <Button disabled={!idle} onClick={backUp}>{s.backup ? 'Back up somewhere else…' : 'Back up the vault…'}</Button>
          <Button disabled={!idle} title="Reads every encrypted file and makes sure it's whole. Damaged ones come back from the backup." onClick={() => go('vault_check')}>Check every file</Button>
          {s.backup && <Button disabled={!idle} title="Tries whether the backup really opens without Hizou" onClick={() => setOpen('practise')}>Practise a rescue…</Button>}</div></>}
      {s.deleted + s.replaced > 0 && <div className="hz-row"><span>{[s.deleted && many(s.deleted, 'deleted file'), s.replaced && many(s.replaced, 'older version')].filter(Boolean).join(' and ')} in the Bin, kept for 30 days.</span>
        <Button icon="trash" onClick={openBin}>Open the Bin</Button></div>}
      <div className="hz-row"><Button variant="ghost" disabled={!idle || busy || inside + s.deleted + s.replaced > 0} onClick={() => setOpen('off')}>Turn off encryption…</Button>{inside + s.deleted + s.replaced > 0 && <span>Put every folder back first{own > 0 && ', take the files out of the vault\'s own folders'}{s.deleted + s.replaced > 0 && ', and empty the bin'}.</span>}</div>
      <p>If Hizou itself ever stops working, the program "Hizou Rescue" in the vault folder gets your files out without it, with the password or the recovery key. If the program there was changed, Hizou puts its own back when it opens.</p>
      {open === 'practise' && <Practise s={s} close={() => setOpen('')} start={(a) => start('vault_practise', a)} />}
      {open === 'remove' && <RemoveOriginals roots={extra} safe={s.backedUp} backUp={backUp} close={() => setOpen('')} start={(a) => start('vault_remove_originals', { ...a, roots: extra.map((r) => r.id) })} />}
      {open === 'off' && <TurnOff close={() => setOpen('')} start={(a) => start('vault_off', a)} />}</section>
  );
}

/** Ordinary copies of encrypted files, in a folder you choose. */
export async function saveCopies(rows: Row[], say: Say) {
  const to = await pickFolder({ directory: true, title: rows.length === 1 ? 'Where should the copy go?' : 'Where should the copies go?' });
  if (typeof to === 'string') invoke('vault_export', { files: rows.map((r) => r.id), to }).catch(say);
}

/** The ones that couldn't be done, with why. */
export function VaultTrouble({ done, close }: { done: VaultDone; close: () => void }) {
  return (
    <Dialog title={`${many(done.sum!.failed, 'file')} couldn't be done`} onClose={close}>
      <p>{vaultNews(done)} Nothing happened to these:</p>
      <div className="hz-trouble">{done.sum!.why.map((w) => <p key={w} className="hz-path">{w}</p>)}{done.sum!.failed > done.sum!.why.length && <p>and {done.sum!.failed - done.sum!.why.length} more</p>}</div>
      <div className="hz-row"><Button variant="primary" onClick={close}>OK</Button></div></Dialog>
  );
}
