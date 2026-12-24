// Which world Hizou is in. A world is a theme with a gate and a place of its own; the plain themes
// have the storehouse. The drawings are shared with the installer.
import { anyWorld, WORLDS as ALL } from '../installer/ui/worlds.js';
import { key, tr } from './words';
export { gate, palette, scene, THINGS, worldOf } from '../installer/ui/worlds.js';

[key('Storehouse'), key('Shrine at night'), key('Night train'), key('Deep sea'), key('Moon castle'), key('Snowed-in inn'), key('Neon city'), key('Clockwork'), key('Crimson manor')];
/** Each world by its name. */
export const WORLDS = Object.fromEntries(Object.entries(ALL).map(([id, name]) => [id, tr(name)])) as typeof ALL;

export const SURPRISE = 'surprise';
const KEY = 'hizou.theme';

// A new install starts in the world its installer showed (src-tauri/src/lib.rs passes it on).
const first = (window as any).hizouWorld as string | undefined;
if (first && first in WORLDS && !localStorage.getItem(KEY)) localStorage.setItem(KEY, JSON.stringify(first));

/** The theme to show for a choice. A surprise is never the one you had last. */
export function lookFor(theme: string) {
  if (theme !== SURPRISE) return theme;
  const look: string = anyWorld(localStorage.getItem('hizou.look') ?? '');
  localStorage.setItem('hizou.look', look);
  sessionStorage.setItem('hizou.look', look);
  return look;
}
/** The look this start of Hizou has. Adding a folder loads the page again and keeps it. */
export const startLook = (theme: string) => (theme === SURPRISE && sessionStorage.getItem('hizou.look')) || lookFor(theme);
