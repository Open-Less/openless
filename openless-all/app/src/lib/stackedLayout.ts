export function applyStackedLayoutFromPrefs(_stackedRowLayout?: boolean): void {
  delete document.documentElement.dataset.olStackedLayout;
}
