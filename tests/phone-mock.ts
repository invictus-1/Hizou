// A made-up phone and library, to look at the phone's pages in a browser (npm run dev:phone). The app
// never has this: main.tsx only loads it from the dev server.
//
//   ?new       nothing has been brought yet         ?gate   there's a password ("test")
//   ?own&sealed  the phone's own folders, encrypted, so files can be deleted
//   ?own&sealed&mix   with the vault's own folders, and ordinary files that can go into it; &pin with a PIN (1234)
//   ?n=20000   how many files                        ?theme=shrine
//   ?lang=de   the language; &long makes every text 40 % longer (tests/langs-web.mjs)
const ask = new URLSearchParams(location.search), N = Number(ask.get('n') ?? 600), DAY = 864e5, NOW = Date.UTC(2026, 11, 1);
let fresh = ask.has('new'), shut = ask.has('gate'), access = !fresh, callbacks = 0;
const ears = new Map<string, Set<number>>(), heard = new Map<number, (e: unknown) => void>();
if (ask.has('theme')) localStorage.setItem('hizou.theme', JSON.stringify(ask.get('theme')));
const emit = (event: string, payload: unknown) => ears.get(event)?.forEach((id) => heard.get(id)?.({ event, id, payload }));

const folders = [[1, 1, null, 'Library', 'E:\\Library'], [2, 1, 1, 'Films', 'E:\\Library\\Films'], [3, 1, 1, 'Gallery', 'E:\\Library\\Gallery'], [4, 1, 3, 'Chapter 10', 'E:\\Library\\Gallery\\Chapter 10'], [5, 1, 3, 'Chapter 2', 'E:\\Library\\Gallery\\Chapter 2']];
const rnd = (i: number, n: number) => ((Math.imul(i + 1, 0x9e3779b1) >>> 0) / 2 ** 32) * n;
const SHAPES = [[1200, 1800], [1920, 1080], [1000, 1000], [2400, 1600], [900, 2000]];
/** id, item, kind, main, folder, name, title, size, modified, created, added, missing, w, h, dur, plays, played, o, fav, resume, watched, media, real, sealed, ord */
const rows = Array.from({ length: N }, (_, i) => {
  const video = i % 4 === 0, [w, h] = video ? (i % 12 ? [1920, 1080] : [1080, 1920]) : SHAPES[Math.floor(rnd(i, 5))], t = NOW - rnd(i * 7, 900) * DAY, dur = video ? 60 + rnd(i, 3000) : 0;
  return [i + 1, i + 1, video ? 0 : 1, 1, video ? 2 : 3 + (i % 3), video ? `Film ${i + 1}.mp4` : `Page ${i + 1}.jpg`, i % 9 ? null : `A day out, part ${i + 1}`, 1e6 + rnd(i, 9e8), t, t, t, 0, w, h, dur, i % 5 ? 0 : 3, i % 5 ? 0 : t + DAY, i % 11 ? 0 : 2, i % 7 ? 0 : 1, video && i % 16 === 0 ? dur * 0.4 : 0, 0, video ? 5 : 1, null, 2, i];
});
const TAGS = ['mountain', 'river', 'lantern', 'blue sky', 'forest', 'night', 'train', 'cat', 'window', 'snow', 'garden', 'umbrella', 'sea', 'tea', 'red door', 'autumn'].map((n, i) => [i + 1, n, i % 8 === 2 ? 1 : 0, i === 4 ? 1 : 0, 0]);
const tagged = rows.map((_, i) => TAGS.flatMap((t, k) => ((i * 7 + k * 3) % 11 < 3 ? [t[0] as number] : [])));

function tagBytes() {
  const head = new TextEncoder().encode(JSON.stringify(TAGS).replace(/]$/, '') + ' '.repeat((4 - ((JSON.stringify(TAGS).length) % 4)) % 4) + ']'), n = N + 2, ids = tagged.flat();
  const out = new ArrayBuffer(12 + head.length + n * 4 + ids.length * 4), v = new DataView(out);
  v.setUint32(0, head.length, true); new Uint8Array(out, 4, head.length).set(head); v.setUint32(4 + head.length, n, true); v.setUint32(8 + head.length, n - 1, true);
  const at = new Uint32Array(out, 12 + head.length, n); let sum = 0;
  for (let i = 1; i <= N; i++) { at[i] = sum; sum += tagged[i - 1].length; }
  at[N + 1] = sum; new Uint32Array(out, 12 + head.length + n * 4).set(ids);
  return out;
}

/* ---------- a video that only counts ---------- */
let queue: number[] = [], at = 0, pos = 0, paused = false, speed = 1, autoplay = false;
const film = () => rows[queue[at] - 1];
const tell = (resumed = false) => { const r = film(); emit('player-tabs', [{ id: 1, file: r[0], on: true }]); emit('player', { title: r[6] ?? r[5], plays: r[15], o: r[17], index: at + 1, total: queue.length, marks: [{ t: (r[14] as number) * 0.3, name: 'The bridge' }], resumed, autoplay }); };
const load = () => { const r = film(); pos = r[19] as number; paused = false; tell(pos > 5); };
setInterval(() => {
  if (!queue.length) return;
  const r = film(), dur = r[14] as number;
  if (!paused) pos = Math.min(dur, pos + 0.25 * speed);
  emit('player-time', { pos, dur, paused, end: pos >= dur, busy: false, w: r[12], h: r[13], speed });
}, 250);
const changed = (r: unknown[]) => emit('rows', [[...r]]);
const player = (what: string, value: string | null) => {
  if (what === 'pause') paused = value === 'yes'; else if (what === 'seek' || what === 'scrub') pos = Number(value); else if (what === 'speed') speed = Number(value);
  else if (what === 'close') { queue = []; emit('player', null); } else if (what === 'next') { at++; load(); } else if (what === 'prev') { at--; load(); }
  else if (what === 'o') { const r = film(); (r[17] as number)++; changed(r); tell(); } else if (what === 'autoplay') { autoplay = !autoplay; tell(); }
};

const TREE: Record<string, string[]> = { '/storage/emulated/0': ['DCIM', 'Download', 'Hizou backup', 'Movies', 'Pictures'], '/storage/emulated/0/Download': ['Old things'] };
const own: any[] = ask.has('own') ? [{ id: 2 ** 40 + 1, path: '/storage/emulated/0/DCIM', there: true, guard: 0, files: 5210, bytes: 4.1e10, sealed: ask.has('lost') ? 5210 : 0, originals: 0, lost: ask.has('lost') ? 12 : 0 }] : [];
/* ---------- encrypting that only counts ---------- */
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms)), dirs: any[] = [];
let password = ask.has('gate') || !ask.has('own') ? 'test' : '', sealed = !ask.has('own') || ask.has('sealed'), running: any = null, stop = false, pending = '';
function work(what: string, name: string, then: () => void) {
  const total = 1240, all = 9.3e9; let done = 0; stop = false;
  const t = setInterval(() => {
    done = Math.min(total, done + 17);
    if (done < total && !stop) return emit('vault', (running = { what, done, total, bytes: (all * done) / total, all }));
    clearInterval(t); running = null; if (!stop) then(); emit('vault', null);
    emit('vault-done', { what: name, sum: { done, bytes: (all * done) / total, failed: ask.has('bad') ? 2 : 0, why: ask.has('bad') ? ['/storage/emulated/0/DCIM/Camera/one.jpg changed while it was read', '/storage/emulated/0/DCIM/Camera/two.mp4 cannot be read'] : [], repaired: 0, renewed: 0, stopped: stop, full: false, others: 0 } });
  }, 100);
}
/* ---------- deleting ---------- */
const binned: any[] = ask.has('bin') || ask.has('own') ? [3, 7, 12, 14, 21].map((n, i) => ({ key: `v:${n}`, file: n, item: n, name: `Page ${n}.jpg`, place: '/storage/emulated/0/DCIM', video: i === 2, older: i > 2, here: i === 4, at: Date.now() - i * 4 * DAY, until: Date.now() + (30 - i * 4) * DAY, size: 2e6 + i * 3e5, cover: i !== 1 && i < 3, android: i === 0 })) : [];
const take = (keys: string[]) => keys.map((k) => binned.splice(binned.findIndex((b) => b.key === k), 1)[0]);
let cutting = { at: 0, dur: 0, paused: true }, cutTimer = 0, logging = true;
/* ---------- the vault's own folders ---------- */
let touch = ask.has('finger');
let pin = ask.has('pin') ? '1234' : '', locked = !!pin;
const roots: any[] = [{ id: 1, path: 'E:\\Library', private: false, videos: true, images: true }, ...own.map((o) => ({ id: o.id, path: o.path, private: false, videos: true, images: true }))];
const safe = (id: number, parent: number | null, name: string, path: string) => { folders.push([id, 1000, parent, name, path]); return id; };
const hidden = new Set<number>();
if (ask.has('own') && sealed) { roots.push({ id: 1000, path: '/<Vault>', private: false, videos: true, images: true }); safe(100, null, 'Vault', '/<Vault>'); safe(101, 100, 'Trips', '/<Vault>/Trips'); safe(102, 101, 'Japan', '/<Vault>/Trips/Japan'); safe(103, 100, 'Letters', '/<Vault>/Letters'); dirs.push({ id: 5, path: '/storage/emulated/0/Hizou Phone Vault', here: !ask.has('away'), now: true, free: 2.6e10, waits: ask.has('waits'), unread: ask.has('unread'), used: true });
  for (const r of rows.slice(0, 9)) { r[4] = 101; r[23] = 2; }
  if (ask.has('mix')) for (const r of rows.slice(9)) r[23] = 0; }
const folderOf = (id: number) => folders.find((f) => f[0] === id) as any[];
const commands: Record<string, (a: any) => unknown> = {
  finger: () => ({ on: touch, can: ask.has('nofinger') ? 'empty' : '' }), finger_off: () => { touch = false; }, finger_set: async ({ password: p }) => { await wait(400); if (p !== password) throw "That's not it."; touch = true; }, finger_enter: async () => { await wait(1500); if (ask.has('cancel')) throw ''; shut = false; },
  safe_make: async ({ up, name }) => { await wait(150); const u = folderOf(up ?? 100) ?? folderOf(safe(100, null, 'Vault', '/<Vault>')); if (folders.some((f) => f[4] === `${u[4]}/${name}`)) throw "There's something with that name already."; return safe(200 + folders.length, u[0], name, `${u[4]}/${name}`); },
  safe_change: async ({ id, name, into }) => { await wait(150); const f = folderOf(id); if (name) f[3] = name; if (into) f[2] = into; const u = folderOf(f[2]); f[4] = `${u[4]}/${f[3]}`; },
  safe_remove: async ({ id }) => { if (rows.some((r) => r[4] === id) || folders.some((f) => f[2] === id)) throw "This folder isn't empty. Move or delete what's in it first."; folders.splice(folders.findIndex((f) => f[0] === id), 1); },
  safe_hide: ({ id, on }) => { const f = folderOf(id); if (on) { hidden.add(id); roots.push({ id: 2000 + id, path: f[4], private: true, videos: true, images: true }); f[1] = 2000 + id; } else { hidden.delete(id); roots.splice(roots.findIndex((r) => r.id === 2000 + id), 1); f[1] = 1000; } },
  safe_rename: ({ file, name }) => { const r = rows[file - 1] as any[]; r[5] = name + r[5].slice(r[5].lastIndexOf('.')); },
  safe_in: ({ files, to, keep, forGood, password: p }) => { if (forGood && p !== password) throw "That's not it."; work(keep ? 'Copying into the vault' : 'Moving into the vault', keep ? 'copy' : 'in', () => { if (!keep) for (const f of files) { (rows[f - 1] as any[])[4] = to ?? 100; (rows[f - 1] as any[])[23] = 2; } }); },
  safe_out: ({ files }) => work('Taking out of the vault', 'out', () => { for (const f of files) { (rows[f - 1] as any[])[4] = 3; (rows[f - 1] as any[])[23] = 0; } }),
  set_pin: async ({ old, new: next }) => { await wait(300); if (pin && old !== pin) throw "That isn't the current PIN."; pin = next; locked = false; },
  set_root: ({ id, private: on }) => { roots.find((r) => r.id === id).private = on; },
  words: async () => {
    const lang = ask.get('lang') ?? 'en', words = lang === 'en' ? {} : (await import(`../src/lang/${lang}.json`)).default as Record<string, string | string[]>;
    const longer = (s: string) => `${s}${s.length > 12 ? ' ' : ''}${'wxyz '.repeat(s.length).slice(0, Math.max(1, Math.round(s.length * 0.4))).trim()}¦`;
    return { lang, chosen: null, words: ask.has('long') ? Object.fromEntries(Object.entries(words).map(([k, v]) => [k, Array.isArray(v) ? v.map(() => longer(k.split('||')[0])) : longer(k.split('||')[0])])) : words };
  },
  gate_shut: () => shut,
  gate_enter: ({ password }) => { if (password !== 'test') throw "That's not it."; shut = false; },
  gate_close: () => { shut = true; emit('locked', true); },
  phone_start: () => ({ access, places: [{ path: '/storage/emulated/0', name: 'This phone', free: 2.6e10 }, ...(ask.has('card') ? [{ path: '/storage/1234-ABCD', name: 'SD card', free: 1.1e11 }] : [])], patience: 1, new: fresh, from: fresh || ask.has('own') ? null : '/storage/emulated/0/Hizou backup', there: true, own: own.length > 0, left: ask.has('left') ? '/storage/emulated/0/Hizou Phone Vault' : null, bin: !ask.has('old') }),
  phone_allow: () => { access = true; },
  phone_folders: ({ path }) => ({ path, up: path.replace(/\/[^/]+$/, ''), vault: path.endsWith('backup'), folders: (TREE[path] ?? []).map((name) => ({ name, path: `${path}/${name}`, vault: name.endsWith('backup') })) }),
  phone_bring: async ({ password }) => { await new Promise((r) => setTimeout(r, 900)); if (password !== 'test') throw "That's not it."; fresh = false; },
  phone_own: () => ({ folders: own, usual: ['DCIM', 'Pictures', 'Movies', 'Download'].map((n) => `/storage/emulated/0/${n}`).filter((p) => !own.some((o) => o.path === p)) }),
  phone_add: async ({ paths }) => { await new Promise((r) => setTimeout(r, 400)); for (const path of paths) own.push({ id: 2 ** 40 + 1 + own.length, path, there: true, guard: 0, files: 1240, bytes: 9.3e9, sealed: 0, originals: 0, lost: 0 }); fresh = false; commands.phone_look({}); },
  phone_remove: ({ id }) => { own.splice(own.findIndex((o) => o.id === id), 1); },
  phone_look: () => { let n = 0; const t = setInterval(() => { n += 60; if (n < 900) emit('job', { what: 'Making covers and previews', done: n, total: 900 }); else { clearInterval(t); emit('job', null); } }, 250); },
  phone_password: async ({ old, new: next }) => { await wait(500); if (password && old !== password) throw "That's not it."; password = next; return next && !old ? 'ABCD-EFGH-JKLM-NPQR-STUV-WXYZ' : null; },
  phone_vault: () => { dirs.push({ id: 5, path: '/storage/emulated/0/Hizou Phone Vault', here: true, now: true, free: 2.6e10 }); },
  vault_status: () => ({ on: sealed, dirs, roots: [...own.map((o) => ({ ...o, sealedBytes: 0 })), ...(folderOf(100) ? [{ id: 2 ** 40 + 900, path: '/<Vault>', safe: true, guard: 2, files: 9, bytes: 9e7, sealed: 9, sealedBytes: 9e7, originals: 0 }] : [])], checked: null, backup: null, backupAt: null, backedUp: false, keysSure: !ask.has('keys'), waiting: 0, untagged: 0, deleted: ask.has('old') ? 3 : 0, replaced: 0, running, last: null }),
  vault_begin: async ({ password: p }) => { await wait(700); pending = p; return 'ABCD-EFGH-JKLM-NPQR-STUV-WXYZ'; },
  vault_cancel: () => null,
  vault_confirm: async ({ recovery }) => { await wait(700); if (recovery.replace(/[^a-z]/gi, '').toUpperCase() !== 'ABCDEFGHJKLMNPQRSTUVWXYZ') throw "That isn't the key."; password = pending; sealed = true; },
  vault_guard: ({ root, guard }) => { own.find((o) => o.id === root).guard = guard; },
  vault_encrypt: () => work('Encrypting', 'encrypt', () => own.filter((o) => o.guard).forEach((o) => { o.originals += o.files - o.sealed; o.sealed = o.files; })),
  vault_remove_originals: async ({ password: p }) => { await wait(400); if (p !== password) throw "That's not it."; work('Comparing and removing originals', 'remove', () => own.filter((o) => o.guard === 2).forEach((o) => { o.originals = 0; })); },
  vault_put_back: ({ root }) => work('Putting files back', 'back', () => { const o = own.find((x) => x.id === root); o.sealed = o.originals = o.guard = 0; }),
  vault_check: () => work('Checking', 'check', () => {}), vault_stop: () => { stop = true; }, vault_deleted: () => 3, vault_export: () => null,
  vault_off: async ({ password: p }) => { if (p !== password) throw "That's not it."; sealed = false; },
  bin_list: () => ({ all: [...binned].sort((a, b) => b.at - a.at), away: ask.has('away') ? 2 : 0 }),
  bin_picture: async ({ key }) => { await wait(120); const c = document.createElement('canvas'); c.width = 400; c.height = 300; const x = c.getContext('2d')!; x.fillStyle = `hsl(${(Number(key.slice(2)) * 47) % 360} 55% 45%)`; x.fillRect(0, 0, 400, 300); return (await new Promise<Blob>((r) => c.toBlob((b) => r(b!), 'image/jpeg'))).arrayBuffer(); },
  bin_restore: async ({ keys }) => { await wait(300); const all = take(keys); for (const b of all) if (!b.older && rows[b.file - 1]) rows[b.file - 1][11] = 0; return { done: all.length, failed: 0, why: null, only: 0 }; },
  bin_delete: async ({ keys }) => { await wait(300); return { done: take(keys).length, failed: 0, why: null, only: 0 }; },
  phone_delete: async ({ files }) => { await wait(400); for (const f of files) { const r = rows[f - 1] as any[]; r[11] = 1; binned.push({ key: `v:${f}`, file: f, item: f, name: r[5], place: '/storage/emulated/0/DCIM', video: r[2] === 0, older: false, here: false, at: Date.now(), until: Date.now() + 30 * DAY, size: r[7], cover: true, android: false }); } return { done: files.length, failed: 0, why: null, only: 0 }; },
  phone_patience: () => null, phone_shots: () => null, phone_shade: ({ clear }: { clear: boolean }) => { document.documentElement.dataset.seen = String(clear); return null; }, phone_turn: () => null, phone_bars: () => null, phone_edges: () => null, phone_leave: () => null, lock: () => { locked = !!pin; }, unlock: ({ pin: p }) => { if (p !== pin) throw 'Wrong PIN.'; locked = false; },
  library: () => ({ locked, hasPin: !!pin, hasGate: !!password, sealed, ffmpeg: false, stashDir: null, roots: roots.filter((r) => !locked || !r.private), rows: rows.filter((r) => !locked || !hidden.has(r[4] as number)), folders: folders.filter((f) => !locked || !hidden.has(f[0] as number)), collections: [{ id: 1, name: 'Best of' }], smart: [], collectionItems: [[1, 3], [1, 5], [1, 6]], away: 42 }),
  tags: tagBytes,
  details: ({ file }) => ({ path: `E:\\Library\\${rows[file - 1][5]}`, plays: [NOW], os: [], markers: rows[file - 1][2] ? [] : [{ id: 1, title: 'The bridge', at: 60 }], urls: [], copies: [], tags: tagged[file - 1].map((t) => [t, 0.8, null]), info: { vcodec: 'h264', acodec: 'aac', fps: 29.97, bitrate: null, details: null, date: null } }),
  set_favorite: ({ item, on }) => { rows[item - 1][18] = on ? 1 : 0; changed(rows[item - 1]); },
  set_title: ({ item, title }) => { rows[item - 1][6] = title || null; changed(rows[item - 1]); },
  count_o: ({ item, up }) => { (rows[item - 1][17] as number) += up ? 1 : -1; changed(rows[item - 1]); },
  tag_items: ({ items, name, on }) => { const t = TAGS.find((x) => x[1] === name)![0] as number; for (const i of items) tagged[i - 1] = on ? [...tagged[i - 1], t] : tagged[i - 1].filter((x) => x !== t); return t; },
  play: ({ queue: q, at: a }) => { queue = q; at = a; setTimeout(load, 250); },
  player_do: ({ what, value }) => player(what, value),
  player_tracks: () => JSON.stringify([{ id: 1, type: 'video' }, { id: 1, type: 'audio', lang: 'ja', selected: true }, { id: 2, type: 'audio', lang: 'en' }, { id: 1, type: 'sub', lang: 'en', title: 'Full' }]),
  // Cutting: places every second, in a video without a picture.
  cut_look: async ({ id }) => { await wait(300); const r = rows[id - 1] as any[]; cutting = { at: 0, dur: (r[14] as number) * 1e6, paused: true }; return { dur: cutting.dur, turns: true, w: 1920, h: 1080, turn: 0, sounds: 1, subs: 0, points: [{ at: 0, start: true, more: true, end: false }], secret: false, again: location.search.includes('again') }; },
  cut_crop: () => null, cut_cancel: () => null, cut_still: async () => { const c = new OffscreenCanvas(1280, 720), g = c.getContext('2d')!; g.fillStyle = '#356'; g.fillRect(0, 0, 1280, 720); g.fillStyle = '#e94'; g.beginPath(); g.arc(400, 300, 150, 0, 7); g.fill(); return (await c.convertToBlob({ type: 'image/jpeg' })).arrayBuffer(); },
  cut_points: ({ from, to }) => { const l = []; for (let t = Math.ceil(Math.max(0, from - 1e6) / 1e6) * 1e6; t <= to + 1e6; t += 1e6) l.push({ at: t, start: true, more: true, end: true }); return l; },
  cut_open: () => { clearInterval(cutTimer); cutTimer = setInterval(() => { if (!cutting.paused) cutting.at = Math.min(cutting.dur, cutting.at + 40000); emit('cut-time', { pos: cutting.at / 1e6, paused: cutting.paused, end: cutting.at >= cutting.dur, busy: false }); }, 40) as any; },
  cut_place: () => null, cut_frame: () => 'Clip at 0.04.jpg', cut_fits: ({ ids }) => { if (location.search.includes('nofit')) throw "These videos don't match, so they can't be joined as they are."; return ids.map((file: number) => ({ file, from: 0, to: null })); },
  cut_do: ({ what, value }) => { if (what === 'pause') cutting.paused = !!value; if (what === 'seek' || what === 'scrub') cutting.at = value * 1e6; if (what === 'close') clearInterval(cutTimer); },
  cut_save: async ({ wish }) => { (window as any).wish = wish; if (wish.make) await wait(900); if (wish.make && !wish.make.plain && location.search.includes('hdr')) throw "HDR can't be kept here."; work('Saving the video', wish.replace ? 'cut-over' : 'cut', () => {}); },
  problem_log: () => ({ left: false, on: logging, list: logging ? [{ when: '2026-12-12', version: '1.2.0', place: 'Playing', what: "A video couldn't be opened.", fix: "Check that its drive is connected. If other programs can't play it either, the file is damaged.", code: 21, detail: '', spot: 'trouble.rs 150', times: 2 }] : [], report: 'Hizou 1.2.0, android, times in UTC\n\n2026-12-12  Hizou 1.2.0\nPlaying: A video couldn\'t be opened.\ncode 21, trouble.rs 150, 2 times\n' }),
  problem_clear: () => true, problem_record: ({ on }) => { logging = on; return true; }, problem_page: () => null, problem_crashed: () => false,
  'plugin:event|listen': ({ event, handler }) => { (ears.get(event) ?? ears.set(event, new Set()).get(event)!).add(handler); return handler; },
  'plugin:event|unlisten': ({ event, eventId }) => { ears.get(event)?.delete(eventId); },
};
Object.assign(window, {
  __TAURI_INTERNALS__: {
    transformCallback: (f: (e: unknown) => void) => { heard.set(++callbacks, f); return callbacks; },
    invoke: async (cmd: string, args: any) => { (window as any).asked = [...((window as any).asked ?? []).slice(-200), [cmd, args]]; if (!commands[cmd]) throw `No such command: ${cmd}`; return commands[cmd](args ?? {}); },
  },
  __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => {} },
});
export {};
