// Factual disclosure text for development builds.
import cloudSyncDisclosure from './disclosure.json';

export function syncDisclosure(language: string) {
  return cloudSyncDisclosure[language.toLowerCase().startsWith('zh') ? 'zh-CN' : 'en'];
}
