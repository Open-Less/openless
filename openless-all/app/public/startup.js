performance.mark('openless:html');
let theme = 'system';
try {
  theme = localStorage.getItem('ol.theme');
} catch {
  /* Storage can be disabled; the OS color scheme is the fallback. */
}
const resolvedTheme =
  theme === 'dark' || theme === 'light'
    ? theme
    : matchMedia('(prefers-color-scheme: dark)').matches
      ? 'dark'
      : 'light';
document.documentElement.dataset.olTheme = resolvedTheme;
document.documentElement.style.colorScheme = resolvedTheme;
let storedLocale = null;
try {
  storedLocale = localStorage.getItem('ol.locale');
} catch {
  /* Storage can be disabled; navigator.language is the fallback. */
}
const supportedLocales = ['zh-CN', 'zh-TW', 'en', 'ja', 'ko', 'es', 'fr', 'de'];
const resolvedLocale = supportedLocales.includes(storedLocale)
  ? storedLocale
  : (() => {
      const nav = (navigator.language || '').toLowerCase();
      if (nav.startsWith('zh')) {
        return nav.includes('hant') || nav.includes('tw') || nav.includes('hk') || nav.includes('mo')
          ? 'zh-TW'
          : 'zh-CN';
      }
      const primary = nav.split('-')[0];
      return supportedLocales.includes(primary) ? primary : 'en';
    })();
document.documentElement.lang = resolvedLocale;
document.documentElement.dir = 'ltr';
const kind = new URLSearchParams(location.search).get('window');
if (
  [
    'capsule',
    'capsule-rail',
    'qa',
    'voice-edit',
    'selection-voice-intent',
    'less-computer',
    'less-computer-glow',
  ].includes(kind)
) {
  document.documentElement.dataset.olAux = '';
} else {
  let scale = 1.1;
  try {
    const saved = localStorage.getItem('ol-font-scale');
    if (saved === 'small') scale = 0.9;
    if (saved === 'medium') scale = 1;
    if (saved === 'large') scale = 1.1;
  } catch {
    /* Keep the shared 110% default when storage is unavailable. */
  }
  document.documentElement.style.setProperty('--ol-interface-scale', String(scale));
}
