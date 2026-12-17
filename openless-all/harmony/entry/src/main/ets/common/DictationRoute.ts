/** One routing rule for UI and both native microphone owners. Legacy/imported
 * preferences may still enable system speech alongside an Omni pipeline. */
export function usesSystemDictation(enabled: boolean | undefined, pipelineMode: string): boolean {
  return enabled !== false && pipelineMode === 'traditional';
}
