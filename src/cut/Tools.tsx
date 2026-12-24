// The slower tools for a video (Cutter.tsx), for which it has to be made again (src-tauri/src/make.rs).
import { invoke } from '@tauri-apps/api/core';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { centredRect, CropOverlay } from '../edit/Crop';
import type { Rect } from '../edit/edit';
import { useBack, useEdges } from '../phone/back';
import { Button, cx, Dialog } from '../ui';
import { answered, sentences, tr } from '../words';

/** As make.rs wants it. `crop` is of the picture as it's seen once it's turned. */
export type Change = { crop: [number, number, number, number] | null; speed: number; volume: number; short: number | null; plain?: boolean };
export const SPEEDS = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 2, 3, 4];
export const SIZES = [2160, 1440, 1080, 720, 480];
export const times = (s: number) => `${String(s).replace('0.25', '¼').replace('0.5', '½').replace('0.75', '¾')}×`;
export const turnRect = (r: Rect, cw: boolean): Rect => (cw ? { x: 1 - (r.y + r.h), y: r.x, w: r.h, h: r.w } : { x: r.y, y: 1 - (r.x + r.w), w: r.h, h: r.w });

/** What make.rs says when the colours can't be kept (COLOURS and FINE). */
export type Lost = 'hdr' | 'fine';
export const lostColours = (e: unknown): Lost | null => (answered(e, "HDR can't be kept here.") ? 'hdr' : answered(e, "The fine colours can't be kept here.") ? 'fine' : null);
/** What's said when somebody didn't want to wait. */
export const stopped = (e: unknown) => String(e) === 'stopped';
export function Colours({ what, phone, onYes, onNo }: { what: Lost; phone?: boolean; onYes: () => void; onNo: () => void }) {
  useBack(onNo);
  // Over everything, also when it's asked from a sheet.
  return createPortal(<Dialog title={tr('Change the colours?')} onClose={onNo}>
    <p>{sentences(what === 'hdr' ? (phone ? tr("This has HDR colours, and this phone can't keep them when the video is made again.") : tr("This has HDR colours, and they can't be kept when the video is made again."))
      : phone ? tr("This has finer colours than usual (10 bits), and this phone can't keep them when the video is made again.") : tr("This has finer colours than usual (10 bits), and they can't be kept when the video is made again."),
      tr('Hizou can change them to ordinary colours.'), what === 'hdr' ? tr('It then looks a little less bright on an HDR screen.') : tr("You'll hardly see a difference."))}</p>
    <div className="hz-row"><Button variant="primary" onClick={onYes}>{tr('Change the colours')}</Button><Button variant="ghost" onClick={onNo}>{tr('Go back')}</Button></div>
  </Dialog>, document.body);
}

export function Chips<T extends string | number | null>({ label, all, value, name, pick }: { label: string; all: T[]; value: T; name: (t: T) => string; pick: (t: T) => void }) {
  return <div className="hz-cut-chips" role="radiogroup" aria-label={label}>{all.map((x) => <button key={String(x)} type="button" role="radio" aria-checked={x === value} className={cx('hz-ratio', x === value && 'on')} onClick={() => pick(x)}>{name(x)}</button>)}</div>;
}

type Ratio = 'free' | 'same' | '1:1' | '4:3' | '16:9' | '9:16';
const RATIOS: Record<Ratio, string> = { free: tr('Free'), same: tr('Original'), '1:1': tr('Square'), '4:3': '4:3', '16:9': '16:9', '9:16': '9:16' };
const FULL: Rect = { x: 0, y: 0, w: 1, h: 1 };

/** Choosing a part of the picture, on a still one from the video. In the place of the player. */
export function CropPart({ id, at, turn, size, crop, phone, onDone, onClose, say }: { id: number; at: number; /** Quarters, besides how it's stored. */ turn: number; /** In pixels, turned. */ size: { w: number; h: number }; crop: Rect | null; phone?: boolean; onDone: (c: Rect | null) => void; onClose: () => void; say: (t: unknown) => void }) {
  const [pic, setPic] = useState<ImageBitmap | null>(null), [rect, setRect] = useState(crop ?? FULL), [ratio, setRatio] = useState<Ratio>('free');
  const box = useRef<HTMLDivElement>(null), canvas = useRef<HTMLCanvasElement>(null), [room, setRoom] = useState({ w: 0, h: 0 });
  useEffect(() => {
    let on = true;
    invoke<ArrayBuffer>('cut_still', { id, at }).then((b) => createImageBitmap(new Blob([b], { type: 'image/jpeg' }))).then((p) => on && setPic(p)).catch((e) => { if (on) { say(e); onClose(); } });
    return () => { on = false; };
  }, []);
  useLayoutEffect(() => { const el = box.current!, see = () => setRoom({ w: el.clientWidth, h: el.clientHeight }); see(); const o = new ResizeObserver(see); o.observe(el); return () => o.disconnect(); }, []);
  const aspect = size.w / size.h, pad = phone ? 26 : 34;
  const k = Math.max(0, Math.min((room.w - 2 * pad) / size.w, (room.h - 2 * pad) / size.h)), width = size.w * k, height = size.h * k;
  const img = { left: (room.w - width) / 2, top: (room.h - height) / 2, width, height };
  useLayoutEffect(() => {
    const c = canvas.current;
    if (!pic || !c) return;
    const side = turn % 2 !== 0;
    c.width = side ? pic.height : pic.width; c.height = side ? pic.width : pic.height;
    const g = c.getContext('2d')!;
    g.translate(c.width / 2, c.height / 2); g.rotate((turn * Math.PI) / 2); g.drawImage(pic, -pic.width / 2, -pic.height / 2);
  }, [pic, turn]);
  const ratioOf = (r: Ratio) => (r === 'free' ? null : r === 'same' ? aspect : Number(r.split(':')[0]) / Number(r.split(':')[1]));
  const pick = (r: Ratio) => { setRatio(r); if (r !== 'free') setRect(centredRect(ratioOf(r), aspect)); };
  const done = () => onDone(rect.w > 0.995 && rect.h > 0.995 ? null : rect);
  useBack(phone && onClose);
  // Its corners are near the sides, where Android would go back instead.
  useEdges(phone && !!pic && (() => { const y = box.current?.getBoundingClientRect().top ?? 0; return [rect.y, rect.y + rect.h].map((v): [number, number] => [y + img.top + v * img.height - 48, 96]); }));
  return (
    <div className="hz-cut-crop">
      <div ref={box} className={cx('hz-cut-cropbox', phone && 'hz-editor phone')}>
        {!pic && <div className="hz-editor-wait">{tr('Getting the picture…')}</div>}
        {pic && room.w > 0 && <><canvas ref={canvas} style={img} /><CropOverlay img={img} rect={rect} ratio={ratioOf(ratio)} imgAspect={aspect} pixels={size} onChange={setRect} /></>}
      </div>
      <div className="hz-cut-deck">
        <Chips label={tr('Shape')} all={Object.keys(RATIOS) as Ratio[]} value={ratio} name={(r) => RATIOS[r]} pick={pick} />
        <div className="hz-cut-row"><Button variant="primary" icon="check" disabled={!pic} onClick={done}>{tr('Use this part')}</Button><Button variant="ghost" onClick={() => { setRatio('free'); setRect(FULL); }}>{tr('The whole picture')}</Button><Button variant="ghost" onClick={onClose}>{tr('Cancel')}</Button></div>
      </div>
    </div>
  );
}
