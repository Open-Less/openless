import { createContext, useContext } from 'react';

/** Context callback that navigates to Services -> Local models, or null when unavailable. */
export const LocalModelsNavContext = createContext<(() => void) | null>(null);

export function useLocalModelsNav(): (() => void) | null {
  return useContext(LocalModelsNavContext);
}
