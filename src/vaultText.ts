// What src-tauri/src/secure.rs tells about encrypted files, and how the app says it. For the PC and the phone.
import { bytes, many } from './model';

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
    text: `Hizou put an older library back. The list in ${d.path} says which folders were hidden since, ${d.here ? "and it can't be read" : "but that folder can't be reached"}. Until then your PIN hides everything in the vault's folders, and nothing is deleted for good.`,
    button: 'Go on without it…', title: 'Go on without this list?', more: `Nothing is deleted. But folders you hid after that backup was made can show again until you hide them.${d.here ? '' : ' If you can still connect the drive, do that instead.'}`,
  };
  if (d.unread && !d.here) return {
    text: `Hizou is waiting for the list in ${d.path}. It may say which folders on another drive are hidden.`,
    button: 'Go on without it…', title: 'Go on without this drive?',
    more: 'Reconnect the drive if you can. Continuing without its list may show private files and folder names until you hide them again.',
  };
  if (d.unread) return {
    text: `Some files in ${d.path} aren't shown, because the list that says where they belong can't be read. Some of them may be from a hidden folder.`,
    button: 'Show them…', title: 'Show these files?', more: 'They go where they were first. If some were in a hidden folder, they show until you hide them again.',
  };
  if (!d.here && !d.used && !d.now) return { text: '', button: 'Forget it…', title: 'Forget this folder?', more: "Your library has no file in it. If it turns up again, choose it as the folder for encrypted files, and Hizou finds what's in it." };
  return null;
}

export const vaultText = (j: NonNullable<VaultJob>) => j.what + (j.total > 0 ? ` ${Math.min(j.done + 1, j.total).toLocaleString()} of ${j.total.toLocaleString()}` : '');
export const vaultPart = (j: NonNullable<VaultJob>) => (j.all > 0 ? j.bytes / j.all : j.total > 0 ? j.done / j.total : 1) * 100;

/** What a job did, in a sentence. Null if there's nothing to say. */
export function vaultNews({ what, sum, error }: VaultDone): string | null {
  if (error) return error;
  if (!sum) return null;
  if (what === 'cut' || what === 'cut-over') return sum.stopped ? 'Stopped. Nothing was saved, and nothing changed.' : what === 'cut' ? 'The new video is saved.' : 'Saved. The video as it was is in the Bin for 30 days.';
  const n = `${many(sum.done, 'file')} (${bytes(sum.bytes)})`;
  // With zero completed files a full disk or cancellation is not success.
  const said = !sum.done && (sum.full || sum.stopped) ? '' : {
    encrypt: sum.done ? `Encrypted ${n}. Every one was read back and checked.` : sum.failed ? '' : 'Everything is encrypted already.',
    remove: `Removed ${many(sum.done, 'original')} (${bytes(sum.bytes)}).${sum.others ? ` ${many(sum.others, 'other file')} in those folders ${sum.others === 1 ? "isn't" : "aren't"} Hizou's, so ${sum.others === 1 ? 'it' : 'they'} stayed.` : ''}`,
    in: sum.done ? `${n} ${sum.done === 1 ? 'is' : 'are'} in the vault now.` : '', copy: sum.done ? `Copied ${n} into the vault.` : '', out: sum.done ? `Took ${n} out of the vault${sum.into ? `, into ${sum.into.replace(/^\/storage\/(emulated\/\d+|[^/]+)\//, '')}` : ''}.` : '',
    back: `Put back ${n}.`, export: `Saved ${many(sum.done, 'copy', 'copies')}.`,
    check: `Checked ${many(sum.done, 'file')}.${sum.failed || sum.repaired ? '' : ' They\'re all whole.'}${sum.repaired ? ` ${many(sum.repaired, 'file')} was damaged and came back from your backup. The rest are whole.`.replace(/files was/, 'files were') : ''}${sum.renewed ? ` ${many(sum.renewed, 'bad copy', 'bad copies')} in the backup ${sum.renewed === 1 ? 'was' : 'were'} made again.` : ''}`,
    practise: `The practice worked: the Rescue program opened your backup and read ${sum.done === 1 ? 'the one file' : `all ${many(sum.done, 'file')}`} in it (${bytes(sum.bytes)}). Nothing was saved.${sum.others ? ` ${many(sum.others, 'file')} of your vault ${sum.others === 1 ? "isn't" : "aren't"} in the backup yet, so back up again.` : ''}`,
    backup: sum.done ? `Backed up ${n}.` : sum.failed ? '' : 'The backup is up to date.', off: `Encryption is off.${sum.failed ? '' : ' Everything is ordinary again.'}`, tidy: '',
  }[what] ?? '';
  const rest = [said, sum.full && 'There\'s no more room on that drive, so it stopped there. Make room and go on.', sum.stopped && 'Stopped. You can go on any time.', sum.failed && `${many(sum.failed, 'file')} couldn't be done.`].filter(Boolean).join(' ');
  return rest || null;
}
