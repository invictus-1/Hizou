// Moving scenery keeps the whole screen busy. When nobody has touched it for a while, each thing
// finishes its swing and stays there, and the next touch sets it going again.
const AFTER = 25_000;
const resting = new Map<Animation, number>();
let timer = 0;

const rest = () => {
  for (const a of document.getAnimations()) {
    const t = a.effect?.getComputedTiming(), one = Number(t?.duration);
    if (t?.iterations !== Infinity || !(one > 0) || a.playState !== 'running' || resting.has(a)) continue;
    // Where a swing turns round, or where something that falls has left the picture
    const left = one * (1 - (t.progress == null ? 0 : (Math.max(0, Number(a.currentTime) - Number(t.delay ?? 0)) % one) / one));
    resting.set(a, window.setTimeout(() => a.pause(), Math.max(0, left - 8)));
  }
};

const wake = () => {
  for (const [a, id] of resting) { clearTimeout(id); if (a.playState === 'paused') a.play(); }
  resting.clear();
  clearTimeout(timer);
  timer = window.setTimeout(rest, AFTER);
};

for (const on of ['pointerdown', 'keydown', 'input', 'visibilitychange']) document.addEventListener(on, wake, { capture: true, passive: true });
wake();
