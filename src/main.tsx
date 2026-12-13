import ReactDOM from 'react-dom/client';
import '@fontsource/ibm-plex-sans/400.css';
import '@fontsource/ibm-plex-sans/500.css';
import '@fontsource/ibm-plex-sans/600.css';
import '@fontsource/ibm-plex-mono/400.css';
import '@fontsource/ibm-plex-mono/500.css';
import './styles/tokens.css';
import './styles/themes.css';
import '../installer/ui/worlds.css';
import './styles/components.css';
import './styles/app.css';
import './styles/editor.css';
import './styles/cut.css';
import './styles/store.css';
import App from './App';
import { Whole } from './Broken';
import { watchPage } from './trouble';

watchPage();

// No browser context menu: this is an app, not a page.
window.addEventListener('contextmenu', (e) => e.preventDefault());

ReactDOM.createRoot(document.getElementById('root')!).render(<Whole><App /></Whole>);
