// Editing a picture, on the PC and the phone: turning, flipping and cropping, light and colour, and
// drawing on it. What's on the screen is drawn with the same maths as what's saved (edit.ts and
// marks.ts, from Gazou). Saving replaces the picture, encrypted if it was, and edit.rs keeps the one
// before for 30 days.
import { invoke } from '@tauri-apps/api/core';
import React, { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { label, type Row } from '../model';
import { useBack, useEdges } from '../phone/back';
import { Button, cx, Dialog, Icon, IconButton, type IconName, useOver } from '../ui';
import { centredRect, CropOverlay } from './Crop';
import { Adjust, adjustParams, encode, Edits, hasAdjust, isDirty, NO_ADJUST, NO_EDITS, Rect, renderGeometry } from './edit';
import { moves } from './moving';
import { useKept } from '../kept';
import { leaveNow, useUnsaved } from '../unsaved';
import { geometryMatrix, ImageRect, Mark, Tool } from './marks';
import { MarkupBar, MarksLayer } from './Markup';
import { sentences, tr } from '../words';

type Tab = 'crop' | 'light' | 'markup';
type Ratio = 'free' | 'original' | '1:1' | '4:3' | '16:9';
const RATIOS: Record<Ratio, string> = { free: tr('Free'), original: tr('Original'), '1:1': tr('Square'), '4:3': '4:3', '16:9': '16:9' };
const TABS: Array<{ t: Tab; icon: IconName; label: string }> = [
  { t: 'crop', icon: 'crop', label: tr('Crop and turn') }, { t: 'light', icon: 'brightness', label: tr('Light and colour') }, { t: 'markup', icon: 'pen', label: tr('Draw') },
];
const LIGHT: Array<{ k: keyof Adjust; icon: IconName; label: string }> = [
  { k: 'b', icon: 'brightness', label: tr('Brightness') }, { k: 'c', icon: 'contrast', label: tr('Contrast') },
  { k: 's', icon: 'saturation', label: tr('Saturation') }, { k: 'w', icon: 'temperature', label: tr('Warmth') },
];
/** Kinds Hizou writes back as they are. Others are saved as JPEG (edit.rs takes only these from the page). */
const WRITES = ['jpg', 'jpeg', 'png', 'webp'];
/** The picture on the screen is drawn from a copy this size at most, so sliding stays smooth. */
const PREVIEW = 2400;
/** A phone runs out of memory on bigger ones (a 200 MP photo is 800 MB as pixels). */
const PHONE_MOST = 100e6, PC_MOST = 250e6;
const FULL: Rect = { x: 0, y: 0, w: 1, h: 1 };

export const extOf = (name: string) => name.slice(name.lastIndexOf('.') + 1).toLowerCase();
/** Moving pictures would stop moving, so those aren't edited. */
export const editable = (r: Row, phone?: boolean) => !r.video && !r.missing && extOf(r.name) !== 'gif' && !(r.w * r.h > (phone ? PHONE_MOST : PC_MOST));
const isFull = (r: Rect) => r.x <= 0.0005 && r.y <= 0.0005 && r.w >= 0.999 && r.h >= 0.999;
const turnRect = (r: Rect, cw: boolean): Rect => (cw ? { x: 1 - (r.y + r.h), y: r.x, w: r.h, h: r.w } : { x: r.y, y: 1 - (r.x + r.w), w: r.h, h: r.w });

type Source = { el: HTMLImageElement; url: string; small: HTMLCanvasElement; w: number; h: number };

export function Editor({ row, start, phone, onClose, onSaved, say }: { row: Row; /** Steps from the last time (kept.ts). */ start?: Edits; phone?: boolean; onClose: () => void; onSaved: () => void; say: (t: unknown) => void }) {
  const [src, setSrc] = useState<Source | null>(null);
  const [edits, setEdits] = useState<Edits>(start ?? NO_EDITS);
  const past = useRef<{ undo: Edits[]; redo: Edits[]; key: string; at: number }>({ undo: [], redo: [], key: '', at: 0 });
  const [, bump] = useState(0);
  const [tab, setTab] = useState<Tab>('crop');
  const [ratio, setRatio] = useState<Ratio>('free');
  const [tool, setTool] = useState<Tool>('pen');
  /** The eraser's way of working, kept for when it's picked again. */
  const [eraser, setEraser] = useState<Tool>('rub');
  const pickTool = (t: Tool) => { setTool(t); if (t === 'rub' || t === 'erase') setEraser(t); };
  const [color, setColor] = useState('#ff3b30');
  const [step, setStep] = useState<0 | 1 | 2>(1);
  const [saving, setSaving] = useState(false);
  /** 'window': Hizou itself was asked to close. */
  const [leaving, setLeaving] = useState<boolean | 'window'>(false);
  const cropping = tab === 'crop';
  const dirty = isDirty(edits);
  useUnsaved(dirty && !phone, () => setLeaving('window'));
  const kept = useKept('picture', [row.id], dirty ? edits : null, !!start, phone);

  // The picture itself, whole: through edit.rs, so encrypted ones work too and the canvas may read it.
  useEffect(() => {
    let on = true, url = '';
    (async () => {
      const buf = await invoke<ArrayBuffer>('edit_source', { id: row.id });
      if (moves(new Uint8Array(buf))) throw new Error(tr('This picture moves, and would stop moving if it was edited. So Hizou leaves it as it is.'));
      url = URL.createObjectURL(new Blob([buf]));
      const el = new Image();
      el.src = url;
      await el.decode();
      const w = el.naturalWidth, h = el.naturalHeight;
      if (w * h > (phone ? PHONE_MOST : PC_MOST)) throw new Error(phone ? tr('This picture is too large to edit on a phone.') : tr('This picture is too large to edit.'));
      const k = Math.min(1, PREVIEW / Math.max(w, h)), small = document.createElement('canvas');
      small.width = Math.max(1, Math.round(w * k)); small.height = Math.max(1, Math.round(h * k));
      const g = small.getContext('2d')!;
      g.imageSmoothingQuality = 'high';
      g.drawImage(el, 0, 0, small.width, small.height);
      if (on) setSrc({ el, url, small, w, h });
    })().catch((e) => { if (on) { say(e); onClose(); } });
    return () => { on = false; if (url) URL.revokeObjectURL(url); };
  }, [row.id]);

  /** Changes in a row with the same `key` (one slider, one crop drag) are taken back together. Without
      one, each change is taken back on its own. */
  const apply = (fn: (e: Edits) => Edits, key?: string) => {
    setEdits((prev) => {
      const n = fn(prev), h = past.current, now = Date.now();
      if (n === prev) return prev;
      if (!key || key !== h.key || now - h.at > 700) h.undo.push(prev);
      h.key = key ?? ''; h.at = now; h.redo = [];
      return n;
    });
  };
  const undo = () => { const h = past.current; if (!h.undo.length) return; h.redo.push(edits); h.key = ''; setEdits(h.undo.pop()!); bump((n) => n + 1); };
  const redo = () => { const h = past.current; if (!h.redo.length) return; h.undo.push(edits); h.key = ''; setEdits(h.redo.pop()!); bump((n) => n + 1); };

  // Turning and flipping happen to what's on the screen. With one flip on, the picture's own turn goes
  // the other way round, and a crop box turns along.
  const turn = (cw: boolean) => apply((e) => ({ ...e, turns: e.turns + ((e.flipH !== e.flipV) !== cw ? 1 : -1), crop: e.crop && turnRect(e.crop, cw) }));
  const flip = (h: boolean) => apply((e) => {
    const c = e.crop;
    return h ? { ...e, flipH: !e.flipH, crop: c && { ...c, x: 1 - c.x - c.w } } : { ...e, flipV: !e.flipV, crop: c && { ...c, y: 1 - c.y - c.h } };
  });
  const aspect = () => (!src ? 1 : edits.turns % 2 ? src.h / src.w : src.w / src.h);
  const ratioOf = (r: Ratio) => {
    const a = aspect(), land = a >= 1;
    return r === 'original' ? a : r === '1:1' ? 1 : r === '4:3' ? (land ? 4 / 3 : 3 / 4) : r === '16:9' ? (land ? 16 / 9 : 9 / 16) : null;
  };
  const pickRatio = (r: Ratio) => { setRatio(r); apply((e) => ({ ...e, crop: r === 'free' ? e.crop : centredRect(ratioOf(r), aspect()) }), 'ratio'); };
  const setCrop = (r: Rect) => apply((e) => ({ ...e, crop: isFull(r) ? null : r }), 'crop');
  const setLight = (k: keyof Adjust, v: number) => apply((e) => ({ ...e, adj: { ...e.adj, [k]: v } }), 'light-' + k);
  const addMark = (m: Mark) => apply((e) => ({ ...e, marks: [...e.marks, m] }));
  const removeMark = (id: number) => apply((e) => ({ ...e, marks: e.marks.filter((m) => m.id !== id) }));

  const save = async () => {
    if (!src || saving || !dirty) return;
    setSaving(true);
    try {
      const was = extOf(row.name), ext = WRITES.includes(was) ? was : 'jpg';
      const bytes = await encode(src.el, edits, ext);
      // The phone's page can't send bytes as they are, so there they go as text.
      if (phone) await invoke('edit_save_text', { id: row.id, ext, data: await asText(bytes) });
      else await invoke('edit_save', bytes, { headers: { file: String(row.id), ext } });
      say(ext === was ? tr('Saved. The picture as it was is kept for 30 days.') : tr('Saved as a .{ext} file. The picture as it was is kept for 30 days.', { ext }));
      await kept.done();
      onSaved();
      onClose();
    } catch (e) { say(e); setSaving(false); }
  };
  const leave = () => { if (saving) return; if (dirty) setLeaving(true); else onClose(); };
  useBack(phone && (() => (leaving ? setLeaving(false) : leave())));

  // Keys, on the PC. The viewer and the rest of Hizou wait meanwhile (they look for .hz-cover).
  const keys = useRef<(e: KeyboardEvent) => void>(() => {});
  keys.current = (e) => {
    if (leaving || (e.target as HTMLElement).closest?.('input[type="text"],input:not([type]),textarea')) return;
    const k = e.key.toLowerCase();
    if (e.ctrlKey && k === 'z') { e.preventDefault(); if (e.shiftKey) redo(); else undo(); }
    else if (e.ctrlKey && k === 'y') { e.preventDefault(); redo(); }
    else if (e.ctrlKey && k === 's') { e.preventDefault(); save(); }
    else if (e.key === 'Escape') { e.preventDefault(); leave(); }
    else if (!e.ctrlKey && !e.altKey && (e.target as HTMLElement).tagName !== 'INPUT') {
      if (k === 'r') turn(!e.shiftKey);
      else if (k === 'h') flip(true);
      else if (k === 'v') flip(false);
      else return;
    } else return;
    e.stopPropagation();
  };
  useEffect(() => {
    if (phone) return;
    const k = (e: KeyboardEvent) => keys.current(e);
    addEventListener('keydown', k, true);
    return () => removeEventListener('keydown', k, true);
  }, []);

  // Where the picture goes on the screen.
  const stage = useRef<HTMLDivElement>(null), shell = useRef<HTMLDivElement>(null);
  useOver(shell, !phone);
  const [box, setBox] = useState({ w: 0, h: 0 });
  useLayoutEffect(() => {
    const el = stage.current!, see = () => setBox({ w: el.clientWidth, h: el.clientHeight });
    see();
    const o = new ResizeObserver(see);
    o.observe(el);
    return () => o.disconnect();
  }, []);
  const geo = src && geometryMatrix(src.w, src.h, edits, !cropping);
  const rect: ImageRect | null = useMemo(() => {
    if (!geo || !box.w) return null;
    const pad = phone ? 16 : 32, k = Math.min((box.w - 2 * pad) / geo.w, (box.h - 2 * pad) / geo.h);
    const width = geo.w * k, height = geo.h * k;
    return { left: (box.w - width) / 2, top: (box.h - height) / 2, width, height };
  }, [geo?.w, geo?.h, box.w, box.h]);

  // The corners of the crop are near the sides, where Android would go back instead.
  useEdges(phone && cropping && !leaving && rect && (() => {
    const y = canvas.current?.parentElement?.getBoundingClientRect().top ?? 0, c = edits.crop ?? FULL;
    return [c.y, c.y + c.h].map((v): [number, number] => [y + rect.top + v * rect.height - 48, 96]);
  }));

  // The picture turned, flipped and cropped (not while cropping), from the small copy.
  const canvas = useRef<HTMLCanvasElement>(null);
  useLayoutEffect(() => {
    if (!src || !canvas.current) return;
    const c = renderGeometry(src.small, src.small.width, src.small.height, edits, !cropping), to = canvas.current;
    to.width = c.width; to.height = c.height;
    to.getContext('2d')!.drawImage(c, 0, 0);
  }, [src, edits.turns, edits.flipH, edits.flipV, cropping ? null : edits.crop, cropping, rect ? 1 : 0]);

  const a = adjustParams(edits.adj);
  const pixels = src ? (edits.turns % 2 ? { w: src.h, h: src.w } : { w: src.w, h: src.h }) : { w: 0, h: 0 };
  const toScreen = rect && geo && new DOMMatrix().translate(rect.left, rect.top).scale(rect.width / geo.w).multiply(geo.m);
  const h = past.current;

  return (
    <div ref={shell} tabIndex={-1} className={cx('hz-cover hz-editor', phone && 'phone')} role="dialog" aria-label={tr('Editing {name}', { name: label(row) })}>
      <div className="hz-editor-bar">
        <IconButton icon="close" label={phone ? tr('Close') : tr('Close (Esc)')} onClick={leave} />
        <span className="hz-editor-name">{label(row)}</span>
        <IconButton icon="undo" label={phone ? tr('Undo') : tr('Undo (Ctrl+Z)')} disabled={!h.undo.length} onClick={undo} />
        <IconButton icon="redo" label={phone ? tr('Redo') : tr('Redo (Ctrl+Y)')} disabled={!h.redo.length} onClick={redo} />
        <Button variant="primary" icon="check" disabled={!dirty || saving || !src} onClick={save}>{saving ? tr('Saving…') : tr('Save')}</Button>
      </div>
      <div className="hz-editor-main">
        <div ref={stage} className="hz-editor-stage">
          <svg width="0" height="0" style={{ position: 'absolute' }} aria-hidden>
            <filter id="hz-adjust" colorInterpolationFilters="sRGB">
              <feColorMatrix type="saturate" values={String(a.sat)} />
              <feComponentTransfer>
                <feFuncR type="linear" slope={a.r.slope} intercept={a.r.intercept} />
                <feFuncG type="linear" slope={a.g.slope} intercept={a.g.intercept} />
                <feFuncB type="linear" slope={a.b.slope} intercept={a.b.intercept} />
              </feComponentTransfer>
            </filter>
          </svg>
          {!src && <div className="hz-editor-wait">{tr('Opening the picture…')}</div>}
          {src && rect && (
            <>
              <canvas ref={canvas} className="hz-editor-pic" style={{ ...rect, filter: hasAdjust(edits.adj) ? 'url(#hz-adjust)' : undefined }} />
              {toScreen && (tab === 'markup' || edits.marks.length > 0) && (
                <MarksLayer img={rect} toScreen={toScreen} imgW={src.w} imgH={src.h} src={src.url} marks={edits.marks} tool={tab === 'markup' ? tool : null}
                  color={color} step={step} onAdd={addMark} onRemove={removeMark} tint={hasAdjust(edits.adj) ? 'url(#hz-adjust)' : undefined} />
              )}
              {cropping && <CropOverlay img={rect} rect={edits.crop ?? FULL} ratio={ratioOf(ratio)} imgAspect={aspect()} pixels={pixels} onChange={setCrop} />}
            </>
          )}
        </div>
        <div className="hz-editor-tools">
          <div className="hz-editor-tabs" role="tablist">
            {TABS.map((t) => (
              <button key={t.t} type="button" role="tab" aria-selected={tab === t.t} className={cx('hz-editor-tab', tab === t.t && 'on')} onClick={() => setTab(t.t)}>
                <Icon name={t.icon} />{t.label}
              </button>
            ))}
          </div>
          <div className="hz-editor-panel">
            {tab === 'crop' && (
              <>
                <div className="hz-ed-row">
                  <IconButton icon="rotate-left" label={phone ? tr('Turn left') : tr('Turn left (Shift+R)')} onClick={() => turn(false)} />
                  <IconButton icon="rotate-right" label={phone ? tr('Turn right') : tr('Turn right (R)')} onClick={() => turn(true)} />
                  <IconButton icon="flip-horizontal" label={phone ? tr('Flip sideways') : tr('Flip sideways (H)')} active={edits.flipH} onClick={() => flip(true)} />
                  <IconButton icon="flip-vertical" label={phone ? tr('Flip upside down') : tr('Flip upside down (V)')} active={edits.flipV} onClick={() => flip(false)} />
                </div>
                <div className="hz-ed-chips" role="radiogroup" aria-label={tr('Shape')}>
                  {(Object.keys(RATIOS) as Ratio[]).map((r) => (
                    <button key={r} type="button" role="radio" aria-checked={ratio === r} className={cx('hz-ratio', ratio === r && 'on')} onClick={() => pickRatio(r)}>{RATIOS[r]}</button>
                  ))}
                </div>
                {edits.crop && <Button variant="ghost" onClick={() => setCrop(FULL)}>{tr('Take the crop away')}</Button>}
              </>
            )}
            {tab === 'light' && (
              <>
                {LIGHT.map((l) => <Slider key={l.k} icon={l.icon} label={l.label} value={edits.adj[l.k]} onChange={(v) => setLight(l.k, v)} />)}
                <Button variant="ghost" disabled={!hasAdjust(edits.adj)} onClick={() => apply((e) => ({ ...e, adj: NO_ADJUST }))}>{tr('Put back as it was')}</Button>
              </>
            )}
            {tab === 'markup' && (
              <>
                <MarkupBar tool={tool} onTool={pickTool} eraser={eraser} color={color} onColor={setColor} step={step} onStep={setStep} />
                <Button variant="ghost" icon="trash" disabled={!edits.marks.length} onClick={() => apply((e) => ({ ...e, marks: [] }))}>{tr('Remove all drawing')}</Button>
              </>
            )}
          </div>
          {!phone && <p className="hz-editor-note">{sentences(row.sealed ? tr('Saving replaces the picture, encrypted as it is now.') : tr('Saving replaces the picture.'), tr('The one before is kept for 30 days, under Earlier versions in its details.'))}</p>}
        </div>
      </div>
      {leaving && (
        <Dialog title={tr('Leave without saving?')} onClose={() => setLeaving(false)}>
          <p>{tr('Your changes to {name} will be lost.', { name: label(row) })}</p>
          <div className="hz-row"><Button variant="primary" autoFocus onClick={() => setLeaving(false)}>{tr('Keep editing')}</Button><Button variant="danger" onClick={() => kept.done().then(leaving === 'window' ? leaveNow : onClose)}>{leaving === 'window' ? tr('Close Hizou') : tr('Leave')}</Button></div>
        </Dialog>
      )}
    </div>
  );
}

/** Base64, without a slow loop over every byte. */
const asText = (bytes: Uint8Array) => new Promise<string>((ok, no) => {
  const r = new FileReader();
  r.onload = () => ok(String(r.result).slice(String(r.result).indexOf(',') + 1));
  r.onerror = () => no(r.error);
  r.readAsDataURL(new Blob([bytes as BlobPart]));
});

/** -100 to 100, 0 in the middle. A double-click puts it back to 0. */
function Slider({ icon, label: name, value, onChange }: { icon: IconName; label: string; value: number; onChange: (v: number) => void }) {
  return (
    <label className="hz-slider" style={{ '--pct': `${(value + 100) / 2}%` } as React.CSSProperties}>
      <span className="hz-slider-label"><Icon name={icon} />{name}</span>
      <span className={cx('hz-slider-value', value !== 0 && 'on')}>{value > 0 ? '+' : ''}{value}</span>
      <input type="range" min={-100} max={100} step={1} value={value} aria-label={name} onChange={(e) => onChange(Number(e.target.value))} onDoubleClick={() => onChange(0)} />
    </label>
  );
}
