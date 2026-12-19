#!/usr/bin/env node
// HM-R2 regression test: nine-key host closure fallback.
//
// Covers three layers without any device/build:
//  1. Behaviour of the shared pure-TS T9 expansion (T9Expansion.ts) that
//     both InputSession (legacy Rime path) and ImeLiveController (host
//     fallback) now import.
//  2. Source-level wiring guards: InputSession must delegate (not keep a
//     private copy), and ImeLiveController must keep the host-return
//     contract (one result row per planned query, publish rejection
//     detection, digit-draft fallback, digit row '0' retained).
//
// Run: node tests/ime-actor/t9_host_fallback_test.mjs
import { mkdirSync, copyFileSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { execFileSync } from 'node:child_process';

const root = join(import.meta.dirname, '..', '..');
const ets = join(root, 'entry/src/main/ets');
const stage = join(import.meta.dirname, '.t9_stage');

let failures = 0;
function check(name, ok, detail = '') {
  console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${ok ? '' : ' ' + detail}`);
  if (!ok) failures++;
}

// --- 1. behaviour of T9Expansion (staged with .ts extensions for node) ---
rmSync(stage, { recursive: true, force: true });
mkdirSync(stage, { recursive: true });
copyFileSync(join(ets, 'inputmethod/T9Expansion.ets'), join(stage, 'T9Expansion.ts'));
copyFileSync(join(ets, 'inputmethod/PinyinSyllables.ets'), join(stage, 'PinyinSyllables.ts'));
let text = readFileSync(join(stage, 'T9Expansion.ts'), 'utf8');
text = text.replace("from './PinyinSyllables'", "from './PinyinSyllables.ts'");
rmSync(join(stage, 'T9Expansion.ts'));
writeFileSync(join(stage, 'T9Expansion.ts'), text);
const { t9Queries, t9DigitOf } = await import(join(stage, 'T9Expansion.ts'));

check('digit map: zhi -> 94', t9DigitOf('z') === '9' && t9DigitOf('h') === '4' && t9DigitOf('i') === '4');
check("expansion 64426 contains ni'hao", t9Queries('64426').includes("ni'hao"), JSON.stringify(t9Queries('64426')));
check("expansion 94 contains xi/zhi? no: zhi=944", t9Queries('94').includes('xi') && t9Queries('944').includes('zhi'), JSON.stringify(t9Queries('94')));
check('guard: empty input -> []', t9Queries('').length === 0);
check('guard: digits with 0/1 -> []', t9Queries('10').length === 0 && t9Queries('92a').length === 0);
check('guard: 33 digits -> []', t9Queries('2'.repeat(33)).length === 0);
check('guard: 32 digits bounded (non-empty or empty, no throw)', Array.isArray(t9Queries('6'.repeat(32))));
check('budget: at most 8 queries', t9Queries('9292929').length <= 8);
const q = t9Queries('726');
const splits = q.map(s => s.split("'").length);
check('ordering: fewest syllable splits first', splits.every((n, i) => i === 0 || n >= splits[i - 1]), JSON.stringify(q));
// prefix guard: every expanded query starts with letters that re-encode to
// exactly the original digit string (longer tails are the algorithm's
// deliberate syllable-completion/prediction queries, kept verbatim from the
// pre-extraction InputSession implementation)
for (const d of ['726', '62', '944', '64426']) {
  check(`expansion ${d} starts as ${d}`, t9Queries(d).every(s => Array.from(s.replace(/'/g, '')).slice(0, d.length).map(t9DigitOf).join('') === d), JSON.stringify(t9Queries(d)));
}

// --- 2. source wiring guards ---
const session = readFileSync(join(ets, 'inputmethod/InputSession.ets'), 'utf8');
check('InputSession imports shared T9Expansion', /import \{ t9Queries \} from '\.\/T9Expansion'/.test(session));
check('InputSession injects its t9 expansion into the live controller', /\(digits:string\):Promise<string\[\]>=>this\.t9QueriesFor\(digits\),/.test(session));
check('InputSession delegates localT9Queries (no stale copy)', /private localT9Queries\(digits: string\): string\[\] \{\s*return t9Queries\(digits\);/.test(session) && !session.includes('private static t9DigitOf'));
check('pinyin9 surface adjudicates stale wubi scheme', /if\(surface==='pinyin9'\)\{config\.t9=true;if\(\(config\.scheme\|\|'full'\)\.startsWith\('wubi'\)\)config\.scheme='full';\}/.test(session));
check('t9fb rows routed to literal adopt', /if\(row\.id==='t9fb'\)this\.live\.adopt\(row\)/.test(session));

const controller = readFileSync(join(ets, 'imeactor/ImeLiveController.ts'), 'utf8');
check('controller takes an injected digit expansion', /private t9Expand: \(digits: string\) => Promise<string\[\]>/.test(controller));
check('host fallback uses the injected expansion', /await this\.t9Expand\(digits\)/.test(controller));
check('host fallback exists (fallbackT9)', /private async fallbackT9\(sequence:number,source:string\):Promise<void>/.test(controller));
check('host fallback keeps digit draft row 0', /const rows:LiveRow\[\]=\[\{id:'0',text:source,revision:this\.revision\}\];/.test(controller));
check('host fallback decodes via same decoder', /await this\.decoder\(query\)/.test(controller));
check('host prefers injected t9_queries expansion', /const queries:string\[\]=await this\.t9Expand\(digits\);/.test(controller));
check('publish rejection is detected', /published=!reply\.events\.some\(e=>e\.event==='rejected'\)/.test(controller));
check('one result row per planned query (host return contract)', /for\(const query of queries\)\{if\(this\.closed\|\|sequence!==this\.sequence\)return;try\{const rows:string\[\]=\(await this\.decoder\(query\)\)\.slice\(0,16\);results\.push\(rows\)/.test(controller));
check('empty publish falls back for T9 drafts', /if\(this\.isT9Draft\(\)&&\(!published\|\|allEmpty\)\)\{await this\.fallbackT9\(sequence,source\);return;\}/.test(controller));
check('unplanned T9 draft falls back, other inputs still throw', /catch\(e\)\{if\(this\.isT9Draft\(\)\)\{await this\.fallbackT9\(sequence,source\);return;\}throw e;\}/.test(controller));

rmSync(stage, { recursive: true, force: true });
if (failures) { console.error(`${failures} failure(s)`); process.exit(1); }
console.log('ALL PASS');
