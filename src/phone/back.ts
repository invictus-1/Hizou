// The phone's back button closes whatever was opened last. MainActivity.kt asks here first, and only
// leaves Hizou when there's nothing to close.
import { invoke } from '@tauri-apps/api/core';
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

/** Android goes back when a finger comes in from the side of the screen. Where something has to be dragged from
 *  there, it's the page's: `places` says the top and the height of each (200 at most in all, or Android ignores
 *  the upper ones). Asked again whenever something moves. */
export function useEdges(places: (() => Array<[number, number]>) | null | undefined | false) {
  const live = useRef(places), on = !!places, said = useRef('');
  live.current = places;
  const tell = useRef((at: number[]) => { const s = at.join(); if (s !== said.current) { said.current = s; invoke('phone_edges', { at }).catch(() => {}); } });
  const see = useRef(() => { if (live.current) tell.current(live.current().flat().map(Math.round)); });
  useEffect(() => { see.current(); });
  useEffect(() => {
    if (!on) return;
    const s = () => see.current(), o = new ResizeObserver(s);
    o.observe(document.documentElement); addEventListener('resize', s); addEventListener('scroll', s, true);
    return () => { o.disconnect(); removeEventListener('resize', s); removeEventListener('scroll', s, true); tell.current([]); };
  }, [on]);
}

/** What the phone's own bars and the keyboard cover, for the styles. */
(window as any).hizouInsets = (top: number, right: number, bottom: number, left: number, keys: number) => {
  for (const [k, v] of Object.entries({ top, right, bottom, left, keys })) document.documentElement.style.setProperty('--in-' + k, v + 'px');
  document.documentElement.classList.toggle('typing', keys > 0);
};
