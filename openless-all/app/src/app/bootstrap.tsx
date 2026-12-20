import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { i18nReady } from '../i18n';
import { applyFontScale, readFontScale } from '../lib/fontScale';
import { installImeEnterGuard } from '../lib/imeEnterGuard';
import { initInteractionMode } from '../lib/interactionMode';
import { afterPaint, markStartup } from '../lib/startupMetrics';
import { initThemeMode } from '../lib/themeMode';
import { installTruncationTooltips } from '../lib/truncationTooltip';
import { initTypography } from '../lib/typography';
import { getRuntimeOS } from '../runtime/environment';
import { App } from './App';
import '../styles/tokens.css';
import '../styles/global.css';
import '../styles/overlays.css';
import '../styles/refinements.css';

export function bootstrap() {
  document.documentElement.dataset.olPlatform = getRuntimeOS();
  initThemeMode();
  initInteractionMode();
  installImeEnterGuard();
  installTruncationTooltips();
  applyFontScale(readFontScale());
  markStartup('frontend');
  const root = createRoot(document.getElementById('root')!);
  const render = (languageError?: string) =>
    root.render(
      <StrictMode>
        <App languageError={languageError} />
      </StrictMode>,
    );
  void Promise.all([i18nReady, initTypography()])
    .then(() => {
      render();
      afterPaint('react');
    })
    .catch((error: unknown) => render(String(error)));
}
