// The phone's back button closes whatever was opened last. MainActivity.kt asks here first, and only
// leaves Hizou when there's nothing to close.
import { useEffect, useRef } from 'react';

const open: Array<() => void> = [];
(window as any).hizouBack = () => { const last = open[open.length - 1]; last?.(); return !!last; };

/** While `fn` is there, the back button does it. */
export function useBack(fn: (() => void) | null | undefined | false) {
  const live = useRef(fn), on = !!fn;
  live.current = fn;
  useEffect(() => {
    if (!on) return;
    const me = () => { if (live.current) live.current(); };
    open.push(me);
    return () => { open.splice(open.indexOf(me), 1); };
  }, [on]);
}

/** What the phone's own bars and the keyboard cover, for the styles. */
(window as any).hizouInsets = (top: number, right: number, bottom: number, left: number, keys: number) => {
  for (const [k, v] of Object.entries({ top, right, bottom, left, keys })) document.documentElement.style.setProperty('--in-' + k, v + 'px');
  document.documentElement.classList.toggle('typing', keys > 0);
};
