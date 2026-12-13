// Errors in the page, noted in the problem log (src-tauri/src/trouble.rs). Only where one happened is
// handed over, as a line and a column of Hizou's own code: never the error's text, which can hold a name.
import { invoke } from '@tauri-apps/api/core';

/** Plenty to see what's wrong. An error on every frame mustn't keep Hizou busy. */
let left = 40;

function send(whole: boolean, [line, column]: [number, number]) {
  if (left-- <= 0) return;
  const n = (x: number) => (Number.isInteger(x) && x >= 0 && x < 1e9 ? x : 0);
  invoke('problem_page', { whole, line: n(line), column: n(column) }).catch(() => {});
}

/** The line and column where an error started, from its stack. The text in front is cut off first, and
 *  only places in Hizou's own files count. */
export function placeOf(error: unknown): [number, number] {
  if (!(error instanceof Error) || typeof error.stack !== 'string' || !error.message) return [0, 0];
  const at = error.stack.indexOf(error.message);
  if (at < 0) return [0, 0]; // can't tell the text from the places
  for (const call of error.stack.slice(at + error.message.length).split('\n').slice(1)) {
    const m = /^\s+at (?:.* \()?(https?:\/\/[^\s()]+?):(\d+):(\d+)\)?$/.exec(call);
    if (m && m[1].startsWith(location.origin + '/')) return [Number(m[2]), Number(m[3])];
  }
  return [0, 0];
}

/** React has nothing more to show: the whole page is gone. */
export const pageGone = (error: unknown) => send(true, placeOf(error));

export function watchPage() {
  addEventListener('error', (e) => {
    // (What comes without an error is none: the browser measures a frame later, or a picture didn't load.)
    if (e.error) send(false, placeOf(e.error));
  });
  addEventListener('unhandledrejection', (e) => {
    // Anything else thrown is an answer from Hizou's other half, which notes its own problems.
    if (e.reason instanceof Error) send(false, placeOf(e.reason));
  });
}
