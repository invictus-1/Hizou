// Small movements: an image growing out of its thumbnail, hearts, pages sliding in.
import type { Row } from './model';

export const still = () => matchMedia('(prefers-reduced-motion: reduce)').matches;

// Where you last clicked, for things that start there.
let hand = [0, 0];
addEventListener('pointerdown', (e) => { hand = [e.clientX, e.clientY]; }, true);

// The worlds stop moving while Hizou isn't in front.
const rest = () => document.documentElement.classList.toggle('resting', document.hidden || !document.hasFocus());
for (const t of ['blur', 'focus']) addEventListener(t, rest);
document.addEventListener('visibilitychange', rest);

/** Hearts fly up from where you clicked. */
export function hearts() {
  if (still()) return;
  for (let i = 0; i < 9; i++) {
    const el = document.createElement('i'), a = (i / 9) * Math.PI * 2, far = 34 + (i % 3) * 16;
    el.className = 'hz-heart';
    el.style.left = hand[0] + 'px'; el.style.top = hand[1] + 'px';
    document.body.append(el);
    el.animate([{ transform: 'scale(.2)', opacity: 1 }, { transform: `translate(${Math.cos(a) * far}px,${Math.sin(a) * far - 14}px) scale(${0.7 + (i % 3) * 0.25})`, opacity: 1, offset: 0.55, easing: 'ease-in' },
      { transform: `translate(${Math.cos(a) * far * 1.2}px,${Math.sin(a) * far + 10}px) scale(.2)`, opacity: 0 }], { duration: 620, easing: 'cubic-bezier(.1,.8,.3,1)' }).onfinish = () => el.remove();
  }
}

/** A page coming in: from the right going on, from the left going back. */
export function slide(el: Element | null, way: number) {
  if (el && !still()) el.animate([{ transform: `translateX(${way * 36}px)`, opacity: 0.3 }, { transform: 'none', opacity: 1 }], { duration: 190, easing: 'cubic-bezier(.2,.8,.2,1)' });
}

const pic = (r: Row) => document.querySelector<HTMLImageElement>(`[data-file="${r.id}"] img`);
let ghost: HTMLElement | null = null;
/** The flying copy goes, and the real image shows. */
export function settle() { ghost?.remove(); ghost = null; document.documentElement.classList.remove('growing'); }
/** Grows a thumbnail into the open image, or (back) shrinks it into its place again. */
export function grow(r: Row, box: DOMRect, back = false) {
  settle();
  const img = pic(r), p = img?.getBoundingClientRect();
  if (!img || !p || !img.naturalWidth || !r.w || !r.h || still() || p.bottom < 0 || p.top > innerHeight) return;
  const k = Math.min(box.width / r.w, box.height / r.h), w = r.w * k, h = r.h * k;
  const full = { left: box.x + (box.width - w) / 2 + 'px', top: box.y + (box.height - h) / 2 + 'px', width: w + 'px', height: h + 'px' };
  const small = { left: p.x + 'px', top: p.y + 'px', width: p.width + 'px', height: p.height + 'px' };
  const el = ghost = img.cloneNode() as HTMLElement;
  el.className = 'hz-ghost';
  document.body.append(el);
  if (!back) document.documentElement.classList.add('growing');
  el.animate(back ? [full, small] : [small, full], { duration: back ? 200 : 230, easing: 'cubic-bezier(.2,.8,.2,1)', fill: 'forwards' }).onfinish = () => {
    const real = document.querySelector<HTMLImageElement>('.hz-page img'), done = () => { if (ghost === el) settle(); };
    if (back || !real || real.complete) return done();
    // Still loading: the copy stands in for it.
    real.addEventListener('load', done); setTimeout(done, 3000);
  };
}
