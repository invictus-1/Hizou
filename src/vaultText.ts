// What src-tauri/src/secure.rs tells about encrypted files, and how the app says it. For the PC and the phone.
import { bytes } from './model';
import { said, sentences, tr, trn } from './words';

export type VaultJob = { what: string; done: number; total: number; bytes: number; all: number } | null;
type Sum = { done: number; bytes: number; failed: number; why: string[]; repaired: number; renewed: number; stopped: boolean; full: boolean; others: number; /** The new video, when one was cut. */ made?: number | null; /** The folder that was picked for files that came out. */ into?: string | null };
export type VaultDone = { what: string; sum?: Sum; error?: string };
export type VaultRoot = { id: number; path: string; guard: number; files: number; bytes: number; sealed: number; sealedBytes: number; originals: number; /** One of the vault's own folders (Store.tsx). */ safe?: boolean };
export type VaultDir = { id: number; path: string; here: boolean; now: boolean; free: number | null; /** Its list has to be read before anything else. */ waits: boolean; /** It has files that aren't shown, as its list can't be read. */ unread: boolean; /** The library has files in it. */ used: boolean };
export type VaultStatus = {
  on: boolean; dirs: VaultDir[]; roots: VaultRoot[]; checked: number | null; backup: string | null; backupAt: number | null; backedUp: boolean; keysSure: boolean;
  waiting: number; untagged: number; deleted: number; replaced: number; running: VaultJob; last: VaultDone | null;
};

/** What's wrong with a vault folder, and the way out of it. Null if there's none, or none is needed. */
export function vaultStuck(d: VaultDir): { text: string; button: string; title: string; more: string } | null {
  if (d.waits) return {
    text: d.here ? tr("Hizou put an older library back. The list in {path} says which folders were hidden since, and it can't be read. Until then your PIN hides everything in the vault's folders, and nothing is deleted for good.", { path: d.path })
      : tr("Hizou put an older library back. The list in {path} says which folders were hidden since, but that folder can't be reached. Until then your PIN hides everything in the vault's folders, and nothing is deleted for good.", { path: d.path }),
    button: tr('Go on without it…'), title: tr('Go on without this list?'),
    more: sentences(tr('Nothing is deleted. But folders you hid after that backup was made can show again until you hide them.'), !d.here && tr('If you can still connect the drive, do that instead.')),
  };
  if (d.unread && !d.here) return {
    text: tr('Hizou is waiting for the list in {path}. It may say which folders on another drive are hidden.', { path: d.path }),
    button: tr('Go on without it…'), title: tr('Go on without this drive?'),
    more: tr('Reconnect the drive if you can. Continuing without its list may show private files and folder names until you hide them again.'),
  };
  if (d.unread) return {
    text: tr("Some files in {path} aren't shown, because the list that says where they belong can't be read. Some of them may be from a hidden folder.", { path: d.path }),
    button: tr('Show them…'), title: tr('Show these files?'), more: tr('They go where they were first. If some were in a hidden folder, they show until you hide them again.'),
  };
  if (!d.here && !d.used && !d.now) return { text: '', button: tr('Forget it…'), title: tr('Forget this folder?'), more: tr("Your library has no file in it. If it turns up again, choose it as the folder for encrypted files, and Hizou finds what's in it.") };
  return null;
}
/** What the vault's own bin holds, and for how long. */
export const inBin = (s: { deleted: number; replaced: number }) => {
  const deleted = trn('{n} deleted files', s.deleted), older = trn('{n} older versions', s.replaced);
  return s.deleted && s.replaced ? tr('{deleted} and {older} in the Bin, kept for 30 days.', { deleted, older }) : tr('{what} in the Bin, kept for 30 days.', { what: s.deleted ? deleted : older });
};

export const vaultText = (j: NonNullable<VaultJob>) => (j.total > 0 ? tr('{what} {done} of {total}', { what: said(j.what), done: Math.min(j.done + 1, j.total), total: j.total }) : said(j.what));
export const vaultPart = (j: NonNullable<VaultJob>) => (j.all > 0 ? j.bytes / j.all : j.total > 0 ? j.done / j.total : 1) * 100;

/** What a job did, in a sentence. Null if there's nothing to say. */
export function vaultNews({ what, sum, error }: VaultDone): string | null {
  if (error) return said(error);
  if (!sum) return null;
  if (what === 'cut' || what === 'cut-over') return sum.stopped ? tr('Stopped. Nothing was saved, and nothing changed.') : what === 'cut' ? tr('The new video is saved.') : tr('Saved. The video as it was is in the Bin for 30 days.');
  const n = sum.done, size = bytes(sum.bytes), into = sum.into?.replace(/^\/storage\/(emulated\/\d+|[^/]+)\//, '');
  // With zero completed files a full disk or cancellation is not success.
  const done: Record<string, () => string> = {
    encrypt: () => (n ? trn('Encrypted {n} files ({size}). Every one was read back and checked.', n, { size }) : sum.failed ? '' : tr('Everything is encrypted already.')),
    remove: () => sentences(trn('Removed {n} originals ({size}).', n, { size }), sum.others > 0 && trn("{n} other files in those folders aren't Hizou's, so they stayed.", sum.others)),
    in: () => (n ? trn('{n} files ({size}) are in the vault now.', n, { size }) : ''),
    copy: () => (n ? trn('Copied {n} files ({size}) into the vault.', n, { size }) : ''),
    out: () => (!n ? '' : into ? trn('Took {n} files ({size}) out of the vault, into {into}.', n, { size, into }) : trn('Took {n} files ({size}) out of the vault.', n, { size })),
    back: () => trn('Put back {n} files ({size}).', n, { size }),
    export: () => trn('Saved {n} copies.', n),
    check: () => sentences(trn('Checked {n} files.', n), !sum.failed && !sum.repaired && tr("They're all whole."), sum.repaired > 0 && trn('{n} files were damaged and came back from your backup. The rest are whole.', sum.repaired),
      sum.renewed > 0 && trn('{n} bad copies in the backup were made again.', sum.renewed)),
    practise: () => sentences(trn('The practice worked: the Rescue program opened your backup and read all {n} files in it ({size}). Nothing was saved.', n, { size }), sum.others > 0 && trn("{n} files of your vault aren't in the backup yet, so back up again.", sum.others)),
    backup: () => (n ? trn('Backed up {n} files ({size}).', n, { size }) : sum.failed ? '' : tr('The backup is up to date.')),
    off: () => sentences(tr('Encryption is off.'), !sum.failed && tr('Everything is ordinary again.')),
  };
  return sentences(!n && (sum.full || sum.stopped) ? '' : done[what]?.(), sum.full && tr("There's no more room on that drive, so it stopped there. Make room and go on."), sum.stopped && tr('Stopped. You can go on any time.'),
    sum.failed > 0 && trn("{n} files couldn't be done.", sum.failed)) || null;
}
