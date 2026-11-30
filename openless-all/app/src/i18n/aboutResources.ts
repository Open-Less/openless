import type { SupportedLocale } from './index';

export const aboutResourceMessages = {
  'zh-CN': {
    title: '文档与社区',
    desc: '文档链接、源码仓库、反馈渠道、社区 QQ 群与组件来源。',
  },
  'zh-TW': {
    title: '文件與社群',
    desc: '文件連結、原始碼倉庫、回饋管道、社群 QQ 群與元件來源。',
  },
  en: {
    title: 'Docs & community',
    desc: 'Documentation, source repository, feedback channels, community group, and credits.',
  },
  ja: {
    title: 'ドキュメントとコミュニティ',
    desc: 'ドキュメント、ソースリポジトリ、フィードバック、コミュニティ、コンポーネント出典。',
  },
  ko: {
    title: '문서 및 커뮤니티',
    desc: '문서 링크, 소스 저장소, 피드백 채널, 커뮤니티 및 컴포넌트 출처.',
  },
  es: {
    title: 'Documentación y comunidad',
    desc: 'Documentación, código fuente, comentarios, comunidad y créditos de componentes.',
  },
  fr: {
    title: 'Documentation et communauté',
    desc: 'Documentation, dépôt source, retours, communauté et crédits des composants.',
  },
  de: {
    title: 'Dokumentation & Community',
    desc: 'Dokumentation, Quellcode, Feedback, Community und Komponenten-Nachweise.',
  },
} satisfies Record<SupportedLocale, { title: string; desc: string }>;
