import { useState } from 'react';

export type AppTab =
  | 'overview'
  | 'history'
  | 'usage'
  | 'vocab'
  | 'style'
  | 'marketplace'
  | 'translation'
  | 'quickNote'
  | 'corrections'
  | 'localAsr';

export interface AppState {
  currentTab: AppTab;
  setCurrentTab: (tab: AppTab) => void;
  settingsOpen: boolean;
  setSettingsOpen: (open: boolean) => void;
}

export function useAppState(initialTab: AppTab = 'overview', initialSettings = false): AppState {
  const [currentTab, setCurrentTab] = useState(initialTab);
  const [settingsOpen, setSettingsOpen] = useState<boolean>(initialSettings);
  return {
    currentTab,
    setCurrentTab,
    settingsOpen,
    setSettingsOpen,
  };
}

export function subItemLabelKey(id: AppTab): string {
  if (id === 'style') return 'nav.polishMode';
  return `nav.${id}`;
}

interface NavItem {
  id: AppTab;
  icon: string;
}

export const MORE_TABS: NavItem[] = [
  { id: 'vocab', icon: 'vocab' },
  { id: 'translation', icon: 'translate' },
  { id: 'quickNote', icon: 'history' },
  { id: 'corrections', icon: 'filter' },
];

export const STYLE_TABS: NavItem[] = [
  { id: 'style', icon: 'style' },
  { id: 'marketplace', icon: 'sparkle' },
];

export const MOBILE_BOTTOM_TABS: NavItem[] = [
  { id: 'overview', icon: 'overview' },
  { id: 'history', icon: 'history' },
];
