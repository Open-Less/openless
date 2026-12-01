import { Fragment, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { chineseHeadingParts } from '../../lib/chineseHeading';

export function HeadingText({ children, lang }: { children: ReactNode; lang?: string }) {
  const { i18n } = useTranslation();
  const language = lang ?? i18n?.language ?? '';
  if (typeof children !== 'string') return <>{children}</>;
  const parts = chineseHeadingParts(children, language);
  if (parts.length < 2) return lang ? <span lang={lang}>{children}</span> : <>{children}</>;
  return (
    <span className="ol-heading-words" lang={lang}>
      {parts.map((part, index) => (
        <Fragment key={index}>
          {index > 0 && <wbr />}
          {part}
        </Fragment>
      ))}
    </span>
  );
}
