import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const CORE_SRC = fileURLToPath(new URL('../crates/openless-core/src/', import.meta.url));
const readCore = (rel) => readFileSync(join(CORE_SRC, rel), 'utf8').replace(/\r\n/g, '\n');

// 1. Assistant prompt <-> tools & compaction schema parity.
const assistantPrompt = readCore('assistant/prompt.rs');
const assistantTools = readCore('assistant/tools.rs');
const assistantBudget = readCore('assistant/budget.rs');

const systemPromptMatch = assistantPrompt.match(/const SYSTEM:\s*&str\s*=\s*r#"([\s\S]*?)"#;/);
assert.ok(systemPromptMatch, 'Missing assistant SYSTEM prompt');
const systemPrompt = systemPromptMatch[1];

const compactPromptMatch = assistantPrompt.match(/const COMPACT:\s*&str\s*=\s*r#"([\s\S]*?)"#;/);
assert.ok(compactPromptMatch, 'Missing assistant COMPACT prompt');
const compactPrompt = compactPromptMatch[1];

const defsBlock = assistantTools.match(/fn definitions\(\)[\s\S]*?\.into_iter\(\)/);
assert.ok(defsBlock, 'Missing assistant/tools.rs definitions()');
const declaredTools = [...defsBlock[0].matchAll(/\("([a-z_]+)",\s*"/g)].map((m) => m[1]);
assert.ok(declaredTools.length >= 3, 'Expected read_context/read_page/github_releases definitions');
for (const toolName of declaredTools) {
  assert.ok(
    systemPrompt.includes(toolName),
    `assistant/prompt.rs SYSTEM must reference declared tool "${toolName}"`,
  );
}
for (const coreTool of ['web_search', 'calculator']) {
  assert.ok(
    systemPrompt.includes(coreTool) && assistantTools.includes(`"${coreTool}"`),
    `Core tool "${coreTool}" must align between assistant/prompt.rs and assistant/tools.rs`,
  );
}

const contextKindsMatch = defsBlock[0].match(/"enum":\[([^\]]+)\]/);
assert.ok(contextKindsMatch, 'Missing read_context kind enum in assistant/tools.rs');
const declaredKinds = [...contextKindsMatch[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
for (const kind of declaredKinds) {
  assert.ok(
    systemPrompt.includes(kind),
    `assistant/prompt.rs SYSTEM must document read_context kind "${kind}"`,
  );
}

const compactJsonMatch = compactPrompt.match(/Output only JSON with exactly:\n(\{[\s\S]*?\})\n\nuserState:/);
assert.ok(compactJsonMatch, 'Missing JSON contract block in assistant/prompt.rs COMPACT');
const compactSchema = JSON.parse(compactJsonMatch[1]);
assert.deepEqual(
  Object.keys(compactSchema).sort(),
  ['sourceUrls', 'summary', 'superseded', 'userState'],
  'COMPACT JSON root keys must stay exact',
);

const camelCase = (snake) => snake.replace(/_([a-z])/g, (_, ch) => ch.toUpperCase());
function parseRustStructFields(source, structName, isCamelCase) {
  const match = source.match(new RegExp(`struct ${structName}\\s*\\{([\\s\\S]*?)\\n\\}`));
  assert.ok(match, `Missing struct ${structName} in assistant/budget.rs`);
  return [...match[1].matchAll(/^\s*([a-z_]+)\s*:/gm)]
    .map((m) => (isCamelCase ? camelCase(m[1]) : m[1]))
    .sort();
}

assert.deepEqual(
  parseRustStructFields(assistantBudget, 'SummaryReply', true),
  Object.keys(compactSchema).sort(),
  'assistant/budget.rs SummaryReply fields must match COMPACT prompt JSON root keys',
);
assert.deepEqual(
  parseRustStructFields(assistantBudget, 'UserState', false),
  Object.keys(compactSchema.userState[0]).sort(),
  'assistant/budget.rs UserState fields must match COMPACT prompt userState item keys',
);
assert.deepEqual(
  parseRustStructFields(assistantBudget, 'SupersededInstruction', false),
  Object.keys(compactSchema.superseded[0]).sort(),
  'assistant/budget.rs SupersededInstruction fields must match COMPACT prompt superseded item keys',
);

// 2. Material placement protocol <-> dictation_references.rs parity.
const materialPrompt = readCore('material-placement-system.md');
const dictationRefs = readCore('dictation_references.rs');

const passthroughCharsMatch = dictationRefs.match(/pub const LONG_TEXT_PASSTHROUGH_CHARS:\s*usize\s*=\s*(\d+);/);
assert.ok(passthroughCharsMatch, 'Missing LONG_TEXT_PASSTHROUGH_CHARS in dictation_references.rs');
const passthroughChars = passthroughCharsMatch[1];
assert.ok(
  materialPrompt.includes(`${passthroughChars} 字以内`),
  `material-placement-system.md threshold must match LONG_TEXT_PASSTHROUGH_CHARS (${passthroughChars})`,
);

for (const token of [
  '<openless_copied_materials>',
  'speechBefore',
  'speechAfter',
  'optimize_in_context',
  'passthrough_marker',
  'preview',
  'marker',
  '[OPENLESS_MATERIAL_',
]) {
  assert.ok(
    materialPrompt.includes(token),
    `material-placement-system.md missing protocol token "${token}"`,
  );
  assert.ok(
    dictationRefs.includes(token),
    `dictation_references.rs missing protocol token "${token}"`,
  );
}

// 3. Voice edit & selection intent prompts <-> edit_plan.rs & selection_voice_intent.rs parity.
const promptsRs = readCore('prompts.rs');
const editPlanRs = readCore('edit_plan.rs');
const selectionIntentRs = readCore('selection_voice_intent.rs');

const rootTagMatch = editPlanRs.match(/const EDIT_PLAN_ROOT_TAG:\s*&str\s*=\s*"([^"]+)";/);
assert.ok(rootTagMatch, 'Missing EDIT_PLAN_ROOT_TAG in edit_plan.rs');
const opTagsMatch = editPlanRs.match(/const EDIT_OPERATION_TAGS:\s*&\[&str\]\s*=\s*&\[([\s\S]*?)\];/);
assert.ok(opTagsMatch, 'Missing EDIT_OPERATION_TAGS in edit_plan.rs');
const opTags = [...opTagsMatch[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
assert.ok(opTags.length >= 4, 'Expected EditPlan operation tags');

const xmlPromptFn = promptsRs.match(/pub fn voice_edit_system_prompt_xml\(\)[\s\S]*?\n\}/);
assert.ok(xmlPromptFn, 'Missing voice_edit_system_prompt_xml() in prompts.rs');
assert.ok(
  xmlPromptFn[0].includes(`<${rootTagMatch[1]}>`),
  `voice_edit_system_prompt_xml() must reference <${rootTagMatch[1]}>`,
);
for (const tag of opTags) {
  assert.ok(
    xmlPromptFn[0].includes(`<${tag}`),
    `voice_edit_system_prompt_xml() must document operation <${tag}>`,
  );
}

const jsonPromptFn = promptsRs.match(/pub fn voice_edit_system_prompt_json\(\)[\s\S]*?\n\}/);
assert.ok(jsonPromptFn, 'Missing voice_edit_system_prompt_json() in prompts.rs');
const rawExampleMatch = jsonPromptFn[0].match(/## Example\\n\\\n([\s\S]*?)\n\s*\\n\\/);
assert.ok(rawExampleMatch, 'Missing ## Example JSON block in voice_edit_system_prompt_json()');
const exampleJsonText = rawExampleMatch[1]
  .replace(/\\\n\s*/g, '')
  .replace(/\\$/g, '')
  .replace(/\\n/g, '\n')
  .replace(/\\"/g, '"')
  .replace(/\{\{/g, '{')
  .replace(/\}\}/g, '}')
  .trim();
const parsedExample = JSON.parse(exampleJsonText);
assert.ok(Array.isArray(parsedExample.operations), 'JSON EditPlan example must have operations array');
assert.deepEqual(
  parsedExample.operations.map((op) => op.type),
  opTags,
  'voice_edit_system_prompt_json() example operations must cover EDIT_OPERATION_TAGS in exact parity',
);
assert.equal(typeof parsedExample.summary, 'string', 'JSON EditPlan example must document summary');

const intentEnumMatch = selectionIntentRs.match(/pub enum SelectionVoiceIntent\s*\{([\s\S]*?)\n\}/);
assert.ok(intentEnumMatch, 'Missing SelectionVoiceIntent enum');
const intentVariants = [...intentEnumMatch[1].matchAll(/^\s*([A-Z][A-Za-z0-9]*),/gm)].map((m) =>
  m[1].toLowerCase(),
);
const intentPromptFn = promptsRs.match(/pub fn selection_voice_intent_classification_prompt\(\)[\s\S]*?\n\}/);
assert.ok(intentPromptFn, 'Missing selection_voice_intent_classification_prompt()');
for (const variant of intentVariants) {
  assert.ok(
    intentPromptFn[0].includes(`<intent>${variant}</intent>`),
    `selection_voice_intent_classification_prompt() must document <intent>${variant}</intent>`,
  );
}

// 4. Coding agent guard policy symmetry (Claude deny rules <-> OpenCode guard config).
const guardRs = readCore('coding_agent_guard.rs');
const claudeDenyBlock = guardRs.match(/pub fn default_deny_rules\(\)[\s\S]*?\n\}/);
assert.ok(claudeDenyBlock, 'Missing default_deny_rules() in coding_agent_guard.rs');
const claudeRules = [...claudeDenyBlock[0].matchAll(/"([^"]+)"/g)].map((m) => m[1]);

const claudeBashPrefixes = claudeRules
  .map((r) => r.match(/^Bash\((.+):\*\)$/)?.[1])
  .filter(Boolean);
const claudeEditPaths = claudeRules.map((r) => r.match(/^Edit\((.+)\)$/)?.[1]).filter(Boolean);
const claudeWritePaths = claudeRules.map((r) => r.match(/^Write\((.+)\)$/)?.[1]).filter(Boolean);

const openCodeBashBlock = guardRs.match(/pub fn opencode_bash_deny_prefixes\(\)[\s\S]*?\n\}/);
assert.ok(openCodeBashBlock, 'Missing opencode_bash_deny_prefixes()');
const openCodeBashPrefixes = [...openCodeBashBlock[0].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
assert.deepEqual(
  openCodeBashPrefixes,
  claudeBashPrefixes,
  'OpenCode and Claude Code bash deny prefix lists must remain synchronized',
);

const openCodeGuardBlock = guardRs.match(/pub fn build_opencode_guard_config[\s\S]*?\n\}/);
assert.ok(openCodeGuardBlock, 'Missing build_opencode_guard_config()');
const openCodeEditBlock = openCodeGuardBlock[0].match(/let mut edit[\s\S]*?for pattern in \[([\s\S]*?)\]/);
const openCodeWriteBlock = openCodeGuardBlock[0].match(/let mut write[\s\S]*?for pattern in \[([\s\S]*?)\]/);
assert.ok(openCodeEditBlock && openCodeWriteBlock, 'Missing OpenCode edit/write deny arrays');
const openCodeEditPaths = [...openCodeEditBlock[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
const openCodeWritePaths = [...openCodeWriteBlock[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);

assert.deepEqual(
  openCodeEditPaths,
  claudeEditPaths,
  'OpenCode and Claude Code edit deny paths must remain synchronized',
);
assert.deepEqual(
  openCodeWritePaths,
  claudeWritePaths,
  'OpenCode and Claude Code write deny paths must remain synchronized',
);

const highRiskBlock = guardRs.match(/pub const HIGH_RISK_PATTERNS[\s\S]*?\];/);
assert.ok(highRiskBlock, 'Missing HIGH_RISK_PATTERNS');
const highRiskPatterns = new Set([...highRiskBlock[0].matchAll(/\("([^"]+)",/g)].map((m) => m[1]));

const denyMapBlock = guardRs.match(/pub fn deny_rule_for_pattern[\s\S]*?\n\}/);
assert.ok(denyMapBlock, 'Missing deny_rule_for_pattern()');
const claudeRuleSet = new Set(claudeRules);
for (const m of denyMapBlock[0].matchAll(/"([^"]+)"\s*=>\s*"([^"]+)"/g)) {
  const [, pattern, rule] = m;
  assert.ok(highRiskPatterns.has(pattern), `deny_rule_for_pattern maps unknown pattern "${pattern}"`);
  assert.ok(claudeRuleSet.has(rule), `deny_rule_for_pattern maps "${pattern}" to missing deny rule "${rule}"`);
}

console.log('prompt-code-parity-contract.test.mjs passed');
