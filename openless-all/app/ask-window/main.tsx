import { createRoot } from 'react-dom/client';
import { installTruncationTooltips } from '../src/lib/truncationTooltip';
import '../src/styles/continuous-corners.css';
import '../src/styles/typography.css';
import { AskWindow } from './ask-window';
import { askLocale } from './client';
import { tauriAskClient } from './tauri-client';

const updateLocale = () => { document.documentElement.lang = askLocale(); };
updateLocale();
window.addEventListener('languagechange', updateLocale);
window.addEventListener('storage', (event) => {
  if (event.key === null || event.key === 'ol.locale') updateLocale();
});
createRoot(document.getElementById('ask-root')!).render(<AskWindow client={tauriAskClient} />);
installTruncationTooltips();
