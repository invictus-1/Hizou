import ReactDOM from 'react-dom/client';
import '@fontsource/ibm-plex-sans/400.css';
import '@fontsource/ibm-plex-sans/500.css';
import '@fontsource/ibm-plex-sans/600.css';
import '@fontsource/ibm-plex-mono/400.css';
import '@fontsource/ibm-plex-mono/500.css';
import '../styles/tokens.css';
import '../styles/themes.css';
import '../../installer/ui/worlds.css';
import '../styles/components.css';
import '../styles/app.css';
import '../styles/editor.css';
import '../styles/cut.css';
import '../styles/store.css';
import '../styles/lang.css';
import './phone.css';
import './rest';
import { learn } from '../words';
import { watchPage } from '../trouble';

watchPage();

// A long press is Hizou's own here.
window.addEventListener('contextmenu', (e) => e.preventDefault());

// Only for looking at it in a browser.
const ready = import.meta.env.DEV ? import('../../tests/phone-mock') : null;
// First the language: many texts are looked up as soon as their file is loaded.
Promise.resolve(ready).then(learn).then(() => Promise.all([import('./Phone'), import('../Broken')])).then(([{ default: Phone }, { Whole }]) => ReactDOM.createRoot(document.getElementById('root')!).render(<Whole><Phone /></Whole>));
