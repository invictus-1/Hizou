import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { useEffect, useRef } from 'react';

/** While an edit isn't saved, closing Hizou's window asks first (src-tauri/src/leave.rs). `ask` shows the question. */
export function useUnsaved(dirty: boolean, ask: () => void) {
  const now = useRef(ask); now.current = ask;
  useEffect(() => {
    if (!dirty) return;
    invoke('unsaved', { on: true }).catch(() => {});
    const off = listen('leave', () => { now.current(); invoke('leave_asked').catch(() => {}); });
    return () => { off.then((f) => f()); invoke('unsaved', { on: false }).catch(() => {}); };
  }, [dirty]);
}
/** The answer was to leave it: Hizou closes. */
export const leaveNow = () => { invoke('leave_now').catch(() => {}); };
