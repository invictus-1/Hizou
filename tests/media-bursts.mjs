import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';
// Offline event model. No Android storage or real MediaStore notifications.
const code = readFileSync(new URL('../android/app/src/main/java/app/hizou/library/MainActivity.kt', import.meta.url), 'utf8');
const limit = Number(code.match(/deadline = now \+ (\d+)L/)[1]);
const quiet = Number(code.match(/minOf\(deadline, now \+ (\d+)L\)/)[1]);
assert.match(code, /if \(now >= deadline\) return/);
assert.match(code, /removeCallbacks\(fresh\)\s+deadline = 0L\s+super.onStop/);
console.log('ok   the app stops waiting when it goes away');
function notifications(events) {
  let due = 0, deadline = 0;
  const scans = [];
  for (const now of events) {
    if (due && now >= due) { scans.push(due); deadline = 0; }
    deadline ||= now + limit;
    due = Math.min(deadline, now + quiet);
  }
  return scans.concat(due);
}
assert.deepEqual(notifications([1, 451, 701]), [2201]);
assert.deepEqual(notifications(Array.from({length: 141}, (_, i) => i * 100)), [6000, 12000, 15500]);
assert.deepEqual(notifications([0, 1600]), [1500, 3100]);
console.log('ok   short, continuous and spaced events');
