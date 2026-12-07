export function isTranslationEnabled(translationTargetLanguage: string): boolean {
  return translationTargetLanguage.trim() !== '';
}

/** True when target language matches the sole working language (making translation a no-op). */
export function isTranslationTargetRedundant(
  translationTargetLanguage: string,
  workingLanguages: readonly string[],
): boolean {
  const target = translationTargetLanguage.trim();
  if (target === '') return false;
  return workingLanguages.length === 1 && workingLanguages[0].trim() === target;
}
