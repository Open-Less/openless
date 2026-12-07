export function applyConservativeLayout(_enabled: boolean): void {
  delete document.documentElement.dataset.olConservativeLayout;
}
