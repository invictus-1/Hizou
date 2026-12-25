// The steps of an edit that isn't saved, written into the library while they're made (src-tauri/src/kept.rs), so that
// a shutdown of Windows doesn't take them along. The next start offers them again (App.tsx). Not on the phone.
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { useEffect, useRef } from 'react';
import type { Edits, Rect } from './edit/edit';

export type CutSteps = { a: number; b: number; out: boolean; turn: number; mute: boolean; fine: boolean; crop: Rect | null; speed: number; loud: number; short: number | null };
export type JoinSteps = { mute: boolean; again: boolean };
type Kinds = { picture: Edits; cut: CutSteps; join: JoinSteps };
export type Kept = { [K in keyof Kinds]: { kind: K; files: number[]; steps: Kinds[K] } }[keyof Kinds];

/** This long after the last change. */
const PAUSE = 300;

/** One after the other, so an earlier note never comes after the word that it's done. */
let turn: Promise<unknown> = Promise.resolve();
const inTurn = (command: string, args: Record<string, unknown>) => (turn = turn.then(() => invoke(command, args)).catch(() => {}));
export const forget = (kind: keyof Kinds, files: number[]) => inTurn('forget_edit', { kind, files });

/** Keeps `steps` for as long as something is unsaved. Without any (null) the note goes, if there was one (`had`: from the
    last time). `flush` writes at once, and `done` is for leaving on purpose and after saving. */
export function useKept<K extends keyof Kinds>(kind: K, files: number[], steps: Kinds[K] | null, had: boolean, off = false) {
  const text = steps ? JSON.stringify(steps) : '', all = files.join();
  const state = useRef({ files, text, written: '', noted: had, off, over: false });
  Object.assign(state.current, { files, text, off });
  const flush = async (these?: Kinds[K]) => {
    const s = state.current, now = these ? JSON.stringify(these) : s.text, name = now + s.files.join();
    if (s.off || s.over || s.written === name) return turn;
    s.written = name;
    if (now) { s.noted = true; return inTurn('keep_edit', { kept: { kind, files: s.files, steps: JSON.parse(now) } }); }
    if (s.noted) { s.noted = false; return forget(kind, s.files); }
  };
  const done = async () => { const s = state.current; if (s.off || s.over) return; s.over = true; await forget(kind, s.files); };
  useEffect(() => { if (off) return; const t = setTimeout(flush, PAUSE); return () => clearTimeout(t); }, [text, all, off]);
  // Hizou was asked to close, or Windows shuts down: there may be no next moment.
  useEffect(() => { if (off) return; const heard = listen('leave', () => flush()); return () => { heard.then((f) => f()); }; }, [off]);
  return { flush, done };
}
