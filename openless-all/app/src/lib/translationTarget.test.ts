import { isTranslationEnabled, isTranslationTargetRedundant } from './translationTarget';

function assert(condition: boolean, message: string) {
  if (!condition) throw new Error(message);
}

assert(isTranslationEnabled('') === false, 'empty target should read as disabled');
assert(isTranslationEnabled('   ') === false, 'blank target should read as disabled');
assert(isTranslationEnabled('English') === true, 'a chosen target should read as enabled');

assert(
  isTranslationTargetRedundant('简体中文', ['简体中文']) === true,
  'target equal to the only working language should be flagged redundant',
);
assert(
  isTranslationTargetRedundant(' 简体中文 ', ['简体中文']) === true,
  'surrounding whitespace should not hide a redundant target',
);

assert(
  isTranslationTargetRedundant('繁体中文', ['简体中文']) === false,
  'simplified to traditional is a real conversion',
);

assert(
  isTranslationTargetRedundant('English', ['简体中文', 'English']) === false,
  'multiple working languages should never be flagged',
);

assert(
  isTranslationTargetRedundant('', ['简体中文']) === false,
  'an unset target is disabled, not redundant',
);
assert(
  isTranslationTargetRedundant('English', []) === false,
  'no working languages means nothing to compare against',
);
