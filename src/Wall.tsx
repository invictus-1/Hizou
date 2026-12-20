// The wall: everything in sight plays its preview at once. Only what's on screen does, and only while somebody can see
// it, so a wall of a hundred thousand is as light as one of fifty.
import { memo, useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { mediaUrl, type Row } from './model';
import { sheetOf, shotsOf, type Shot } from './Panels';
import { cx } from './ui';

/** More players than this at once and a browser starts to stutter, or refuses. What's beyond it shows its sheet. */
export const MOST_FILMS = 60;
export type Live = '' | 'film' | 'sheet';

const seen = (on: () => void) => { document.addEventListener('visibilitychange', on); return () => document.removeEventListener('visibilitychange', on); };
export const useSeen = () => !useSyncExternalStore(seen, () => document.hidden);

/** The preview of a video, on top of its cover. Nothing of it shows until it moves, so there's no black in between. */
export const Film = memo(function Film({ item, at, go }: { item: number; at: number; /** Or it stands still where it is. */ go: boolean }) {
  const ref = useRef<HTMLVideoElement>(null), [on, setOn] = useState(false);
  useEffect(() => {
    const v = ref.current!;
    v.src = mediaUrl(`preview/${item}.mp4?${at}`);
    // Let go of at once, and not whenever the browser gets to it: a long scroll would leave hundreds behind.
    return () => { v.pause(); v.removeAttribute('src'); v.load(); };
  }, [item, at]);
  useEffect(() => { const v = ref.current!; if (go) v.play().catch(() => {}); else v.pause(); }, [go, item, at]);
  return <video ref={ref} className={cx('hz-live', on && 'on')} muted loop playsInline preload="auto" disablePictureInPicture disableRemotePlayback tabIndex={-1} aria-hidden="true" onPlaying={() => setOn(true)} />;
});

const sheets = new Map<string, Promise<Shot[]>>();
const shotsFor = (item: number, at: number) => {
  const key = `${item}?${at}`, had = sheets.get(key);
  if (had) return had;
  if (sheets.size > 600) sheets.clear();
  const p = shotsOf(item, at); p.catch(() => sheets.delete(key)); sheets.set(key, p);
  return p;
};
const STEP = 750;

/** For videos without a preview, and for the phone: the little pictures from all through it, one after the other. */
export const Sheet = memo(function Sheet({ item, at, go, w, h }: { item: number; at: number; go: boolean; w: number; h: number }) {
  const [shots, setShots] = useState<Shot[]>([]), [i, setI] = useState(0);
  useEffect(() => {
    let on = true;
    const pic = new Image();
    // Both are there before it shows.
    Promise.all([shotsFor(item, at), new Promise((ok, no) => { pic.onload = ok; pic.onerror = no; pic.src = sheetOf(item, at); })]).then(([s]) => on && setShots(s as Shot[]), () => {});
    return () => { on = false; pic.src = ''; };
  }, [item, at]);
  useEffect(() => {
    if (!go || shots.length < 2) return;
    // Each at a moment of its own, so the wall doesn't blink as one.
    let each = 0;
    const first = window.setTimeout(() => { setI((n) => n + 1); each = window.setInterval(() => setI((n) => n + 1), STEP); }, (item * 137) % STEP);
    return () => { clearTimeout(first); clearInterval(each); };
  }, [go, shots, item]);
  const s = shots[i % (shots.length || 1)];
  if (!s || !s.w || !s.h) return null;
  const k = Math.max(w / s.w, h / s.h);
  return <i className="hz-live hz-sheet on" aria-hidden="true" style={{ width: s.w, height: s.h, backgroundImage: `url(${sheetOf(item, at)})`, backgroundPosition: `-${s.x}px -${s.y}px`, transform: `translate(${(w - s.w * k) / 2}px,${(h - s.h * k) / 2}px) scale(${k})` }} />;
});

/** What a file does on the wall. `films` is how many play already. */
export const liveAs = (r: Row | null | undefined, films: number): Live => (!r?.video || r.missing ? '' : r.media & 2 && films < MOST_FILMS ? 'film' : r.media & 4 ? 'sheet' : '');
