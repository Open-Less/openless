import { createContext } from 'react';

export const ChannelEditorHostContext = createContext<{
  container: HTMLDivElement | null;
  presentation?: 'inline' | 'modal';
  background: HTMLDivElement | null;
  registerClose: (close: (() => void) | null) => void;
} | null>(null);
