import type { SupportedLocale } from './index';

export const aboutResourceMessages = {
  'zh-CN': { website: '官网', docs: '官网文档' },
  'zh-TW': { website: '官網', docs: '官網文件' },
  en: { website: 'Website', docs: 'Website docs' },
  ja: { website: '公式サイト', docs: 'サイトのドキュメント' },
  ko: { website: '공식 웹사이트', docs: '웹사이트 문서' },
  es: { website: 'Sitio web', docs: 'Documentación web' },
  fr: { website: 'Site officiel', docs: 'Documentation du site' },
  de: { website: 'Website', docs: 'Website-Dokumentation' },
} satisfies Record<SupportedLocale, { website: string; docs: string }>;
