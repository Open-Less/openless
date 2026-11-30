import { Fragment, type CSSProperties } from 'react';
import { useTranslation } from 'react-i18next';
import { useReducedMotion } from '../../lib/motion';
import { chineseHeadingParts } from '../../lib/chineseHeading';
import { HeadingText } from '../../ui/layout/HeadingText';

/** Keep the complete text in layout and accessibility from the first frame;
 * only the painted glyphs reveal, so typing never pushes following controls. */
export function RevealText({
  text,
  active = true,
  delay = 0,
  heading = false,
}: {
  text: string;
  active?: boolean;
  delay?: number;
  heading?: boolean;
}) {
  const reduced = useReducedMotion();
  const { i18n } = useTranslation();
  if (!active || reduced) return heading ? <HeadingText>{text}</HeadingText> : <>{text}</>;
  const language = i18n?.language ?? '';
  const chinese = /^zh(?:-|$)/i.test(language);
  const parts = chinese
    ? (heading ? chineseHeadingParts(text, language) : [text])
    : text.split(/([\t\n\r ]+|[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}])/u).filter(Boolean);
  let index = 0;
  const interval = Math.min(48, 2100 / Math.max(1, Array.from(text).length));
  return (
    <span
      className="ol-reveal-text"
      onAnimationEnd={(event) => {
        const glyph = event.target;
        if (glyph instanceof HTMLElement && glyph.classList.contains('ol-reveal-glyph'))
          glyph.style.animation = 'none';
      }}
    >
      <span className="ol-sr-only">{text}</span>
      <span aria-hidden="true" className={chinese && heading && parts.length > 1 ? 'ol-heading-words' : undefined}>
        {parts.map((word, wordIndex) => (
          <Fragment key={wordIndex}>
            {chinese && heading && wordIndex > 0 && <wbr />}
            <span className={chinese ? 'ol-reveal-inline' : 'ol-reveal-word'}>
              {Array.from(word).map((character, characterIndex) => (
                <span
                  className="ol-reveal-glyph"
                  key={characterIndex}
                  style={
                    { '--ol-reveal-delay': `${delay + index++ * interval}ms` } as CSSProperties
                  }
                >
                  {character}
                </span>
              ))}
            </span>
          </Fragment>
        ))}
      </span>
    </span>
  );
}
