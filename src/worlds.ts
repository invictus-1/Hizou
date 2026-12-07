// Which world Hizou is in. A world is a theme with a gate and a place of its own; the plain themes
// have the storehouse. The drawings are shared with the installer.
import { anyWorld, WORLDS } from '../installer/ui/worlds.js';
export { gate, palette, scene, THINGS, worldOf, WORLDS } from '../installer/ui/worlds.js';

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
