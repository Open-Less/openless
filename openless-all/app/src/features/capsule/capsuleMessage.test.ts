import { capsuleMessageText } from './capsuleMessage';

function expect(actual: unknown, expected: unknown, label: string) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(
      `${label}: expected ${JSON.stringify(expected)}, received ${JSON.stringify(actual)}`,
    );
  }
}

const t = (key: string, options?: Record<string, string>) =>
  options ? `${key}${JSON.stringify(options)}` : key;

expect(
  capsuleMessageText('style_llm_missing', t),
  'capsule.styleNeedsLlm',
  'style switch without a language model maps to the short hint',
);
expect(
  capsuleMessageText('empty_transcript', t),
  'capsule.emptyTranscript',
  'empty transcript code keeps its mapping',
);
expect(capsuleMessageText('已切换：正式', t), '已切换：正式', 'other messages pass through');
expect(capsuleMessageText(undefined, t), undefined, 'no message stays absent');
