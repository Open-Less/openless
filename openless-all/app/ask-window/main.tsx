import { createRoot } from 'react-dom/client';
import { installTruncationTooltips } from '../src/lib/truncationTooltip';
import '../src/styles/typography.css';
import { AskWindow } from './ask-window';
import { tauriAskClient } from './tauri-client';

createRoot(document.getElementById('ask-root')!).render(<AskWindow client={tauriAskClient} />);
installTruncationTooltips();
