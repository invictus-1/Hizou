// Checks the password on the gates, on the library tests/tour.mjs left: node tests/gate.mjs <work folder>
import { launch, sleep, soon } from './drive.mjs';

const work = process.argv[2], data = work + '/tour-data';
let fails = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${name} ${extra}`); if (!ok) fails++; };
const type = async (h, text) => { await h.send('Input.insertText', { text }); await h.key('Enter', 'Enter', 13); await h.send('Input.dispatchKeyEvent', { type: 'char', text: '\r', key: 'Enter', windowsVirtualKeyCode: 13 }); await h.calm(); };
const shut = (h) => h.run(`return !!document.querySelector('.wl') && !document.querySelector('.hz-app,.hm,.hz-card')`);
const refused = (h, cmd, args) => h.invoke(cmd, args).then(() => false, (e) => /gates are shut/.test(e.message));
let h = await launch(data);
try {
  await h.run(`localStorage.setItem('hizou.home','true'); localStorage.setItem('hizou.theme','"dark"')`);
  await h.invoke('unlock', { pin: '2468' }).catch(() => {});
  check('no password yet, so the gates open', !(await h.invoke('gate_shut')));
  // Set in Settings, the way a person would
  await h.reload(`localStorage.setItem('hizou.home','false'); localStorage.setItem('hizou.view','{"t":"settings"}')`); await h.until(`document.querySelector('[aria-label="New password"]')`); await h.calm();
  const fill = (label, v) => h.run(`const i=document.querySelector('[aria-label="${label}"]'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(i,${JSON.stringify(v)}); i.dispatchEvent(new Event('input',{bubbles:true}))`);
  const button = (text) => h.run(`const b=[...document.querySelectorAll('button')].find(b=>b.textContent===${JSON.stringify(text)}); if(b.disabled) return false; b.click(); return true`);
  await fill('New password', 'abc'); check('too short is refused', !(await button('Set password')));
  await fill('New password', 'moon rabbit'); await fill('New password again', 'moon rabbid'); check('so are two different ones', !(await button('Set password')));
  await fill('New password again', 'moon rabbit'); await h.shot(work + '/g1-settings.png'); await button('Set password');
  await h.until(`document.querySelector('.hz-recovery')`);
  const key = await h.run(`return document.querySelector('.hz-recovery').textContent`);
  await h.calm(); await h.shot(work + '/g2-key.png');
  check('the recovery key is shown', /^([0-9A-Z]{4}-){5}[0-9A-Z]{4}$/.test(key));
  await button("I've kept it safe"); await h.calm();
  check('a button to shut the gates is there', await h.run(`return [...document.querySelectorAll('.hz-foot button')].some(b=>b.textContent==='Shut the gates')`));
  await h.run(`localStorage.setItem('hizou.home','true')`); await sleep(1500); // (the browser part writes that down a little later)
  await h.close();

  h = await launch(data);
  await h.until(`document.querySelector('.wl')`); await h.calm();
  await h.shot(work + '/g3-shut.png');
  check('it starts shut, with nothing behind', await shut(h));
  for (const [c, a] of [['library', {}], ['stats', {}], ['tabs_open', {}], ['unlock', { pin: '2468' }], ['play', { queue: [1], at: 0 }], ['details', { file: 1 }], ['gate_set', { old: '', new: '' }], ['update_status', {}], ['show_in_folder', { file: 1 }]]) check(`${c} is refused`, await refused(h, c, a));
  check('the field has the keyboard', await h.run(`return document.activeElement.id`) === 'wl-field');
  await type(h, 'moon rabbi'); await h.until(`/not it/.test(document.querySelector('.wl p')?.textContent)`); await h.shot(work + '/g4-wrong.png');
  check('a wrong one is refused', await shut(h) && /not it/.test(await h.run(`return document.querySelector('.wl p').textContent`)));
  await type(h, 'moon rabbit'); await h.calm(); await h.shot(work + '/g5-opening.png');
  await h.until(`!document.querySelector('.wg') && document.querySelector('.hm.lit')`); await h.calm();
  await h.shot(work + '/g6-inside.png');
  check('the right one opens the gates on the hall', (await h.run(`return (await window.__TAURI_INTERNALS__.invoke('library')).hasGate`)) === true);

  // Shutting them again
  await h.invoke('gate_close'); await h.calm();
  check('they shut again', await soon(() => shut(h)) && await refused(h, 'library'));
  await type(h, key.toLowerCase()); await h.until(`!document.querySelector('.wg') && document.querySelector('.hm')`);
  check('the recovery key opens them', !(await refused(h, 'library')));
  await h.invoke('unlock', { pin: '2468' }).catch(() => {});
  await h.reload(); await h.until(`document.querySelector('.hz-side,.hm,.wl')`); await h.calm();
  check('loading the page again doesn\'t ask again', !(await h.run(`return !!document.querySelector('.wl')`)));
  await h.invoke('hide'); await h.calm();
  check('F9 shuts them', await soon(() => shut(h)) && await refused(h, 'library'));

  // Guessing gets slow
  for (let i = 0; i < 5; i++) await h.invoke('gate_enter', { password: 'guess ' + i }).catch(() => {});
  check('after five guesses there\'s a wait', await h.invoke('gate_enter', { password: 'moon rabbit' }).then(() => false, (e) => /Wait/.test(e.message)));
  await sleep(5300);
  check('and then it opens', await h.invoke('gate_enter', { password: 'moon rabbit' }).then(() => true, () => false));
  check('taking it off needs it', await h.invoke('gate_set', { old: 'nope', new: '' }).then(() => false, () => true));
  await h.invoke('gate_set', { old: 'moon rabbit', new: '' });
  check('taken off', !(await h.invoke('library')).hasGate);
  check('no errors in the page', h.errors.length === 0, h.errors.join(' | '));
} catch (e) { fails++; console.log('FAIL', e.stack, h.errors.join(' | ')); await h.shot(work + '/fail.png').catch(() => {}); }
await h.close();
console.log(fails ? `${fails} failed` : 'all good');
process.exit(fails ? 1 : 0);
