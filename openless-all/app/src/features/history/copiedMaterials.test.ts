import type { HistoryReference } from '../../api/contracts';
import {
  formatChineseNumeral,
  formatHistoryImageLabel,
  formatHistoryTextWithReferences,
  matchesHistoryQuery,
} from './copiedMaterials';

function expect(actual: unknown, expected: unknown, label: string) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(
      `${label}: expected ${JSON.stringify(expected)}, received ${JSON.stringify(actual)}`,
    );
  }
}

const zhT = (_key: string, opts?: Record<string, unknown>) => `图片${opts?.index ?? ''}`;
const enT = (_key: string, opts?: Record<string, unknown>) => `Image ${opts?.index ?? ''}`;

expect(formatChineseNumeral(1), '一', '1 -> 一');
expect(formatChineseNumeral(2), '二', '2 -> 二');
expect(formatChineseNumeral(10), '十', '10 -> 十');
expect(formatChineseNumeral(12), '十二', '12 -> 十二');
expect(formatChineseNumeral(20), '二十', '20 -> 二十');
expect(formatChineseNumeral(23), '二十三', '23 -> 二十三');

expect(formatHistoryImageLabel(1, 'zh-CN', zhT), '图片一', 'zh-CN image 1');
expect(formatHistoryImageLabel(3, 'zh-CN', zhT), '图片三', 'zh-CN image 3');
expect(formatHistoryImageLabel(1, 'en', enT), 'Image 1', 'en image 1');

const refs: HistoryReference[] = [
  {
    sequence: 1,
    kind: 'image',
    imageIndex: 1,
    storedFile: 'image-1.png',
    renderedToken: 'file:///Users/demo/openless/copy/copy1.png',
  },
  {
    sequence: 2,
    kind: 'text',
    text: 'TypeError: cannot read property foo',
  },
  {
    sequence: 3,
    kind: 'image',
    imageIndex: 2,
    storedFile: null,
    renderedToken: 'file:///Users/demo/openless/copy/copy2.png',
  },
];

expect(
  formatHistoryTextWithReferences(
    '看下 file:///Users/demo/openless/copy/copy1.png 和 file:///Users/demo/openless/copy/copy2.png',
    refs,
    'zh-CN',
    zhT,
  ),
  '看下 [图片一] 和 [图片二]',
  'replaces raw file urls with numbered image labels',
);

expect(
  matchesHistoryQuery(
    { rawTranscript: '看这个报错', finalText: '请看报错', references: refs },
    'typeerror',
  ),
  true,
  'search matches copied text reference',
);

expect(
  matchesHistoryQuery(
    { rawTranscript: '看这个报错', finalText: '请看报错', references: refs },
    'unrelated',
  ),
  false,
  'search misses unrelated query',
);
