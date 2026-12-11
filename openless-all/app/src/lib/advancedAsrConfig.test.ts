import { parseAdvancedAsrConfig, serializeAdvancedAsrConfig } from './advancedAsrConfig';

function assertEqual(actual: unknown, expected: unknown, name: string) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(`${name}: expected ${JSON.stringify(expected)}, got ${JSON.stringify(actual)}`);
  }
}

const defaults = {
  verboseJson: false,
  chunkDurationMs: null,
  enableItn: true,
  enableDdc: false,
  enableNonstream: false,
};

assertEqual(parseAdvancedAsrConfig(null), defaults, 'null raw falls back to conservative defaults');

assertEqual(parseAdvancedAsrConfig(''), defaults, 'empty raw falls back to conservative defaults');

assertEqual(
  parseAdvancedAsrConfig('not-json'),
  defaults,
  'invalid JSON falls back to conservative defaults',
);

assertEqual(
  parseAdvancedAsrConfig('[1,2]'),
  defaults,
  'non-object JSON falls back to conservative defaults',
);

assertEqual(
  parseAdvancedAsrConfig('{"verboseJson":true}'),
  { ...defaults, verboseJson: true },
  'missing chunkDurationMs stays null',
);

assertEqual(
  parseAdvancedAsrConfig('{"chunkDurationMs":0}'),
  defaults,
  'zero chunk duration means no chunking',
);

assertEqual(
  parseAdvancedAsrConfig('{"chunkDurationMs":30000.9,"verboseJson":false}'),
  { ...defaults, chunkDurationMs: 30000 },
  'chunk duration is floored to integer',
);

assertEqual(
  parseAdvancedAsrConfig('{"verboseJson":"yes"}'),
  defaults,
  'non-boolean verboseJson falls back to false',
);

assertEqual(
  parseAdvancedAsrConfig('{"enableItn":false}'),
  { ...defaults, enableItn: false },
  'explicit false enableItn is honored',
);

assertEqual(
  parseAdvancedAsrConfig('{"enableDdc":true,"enableNonstream":true}'),
  { ...defaults, enableDdc: true, enableNonstream: true },
  'explicit true enableDdc and enableNonstream are honored',
);

assertEqual(
  parseAdvancedAsrConfig(
    serializeAdvancedAsrConfig({
      verboseJson: true,
      chunkDurationMs: 30000,
      enableItn: false,
      enableDdc: true,
      enableNonstream: true,
    }),
  ),
  {
    verboseJson: true,
    chunkDurationMs: 30000,
    enableItn: false,
    enableDdc: true,
    enableNonstream: true,
  },
  'serialize/parse round-trip preserves config',
);

assertEqual(
  JSON.parse(
    serializeAdvancedAsrConfig(
      { ...defaults, enableNonstream: true },
      '{"bailianProtocol":"async-transcription","futureOption":{"enabled":true},"enableNonstream":false}',
    ),
  ),
  {
    bailianProtocol: 'async-transcription',
    futureOption: { enabled: true },
    enableNonstream: true,
    verboseJson: false,
    chunkDurationMs: null,
    enableItn: true,
    enableDdc: false,
  },
  'saving ASR options preserves fields owned by other providers and future versions',
);

for (const raw of ['not-json', '[1,2]', 'null']) {
  assertEqual(
    JSON.parse(serializeAdvancedAsrConfig(defaults, raw)),
    defaults,
    `saving replaces invalid config ${raw} with a config object`,
  );
}
