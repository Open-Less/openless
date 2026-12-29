import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import yaml from 'js-yaml';
import { classifyFileImpact } from '../cicd/lib/impact.mjs';
import { checkIssue, checkPullRequest } from '../cicd/lib/contributions.mjs';

checkPullRequest({ title: 'fix(core): 修复启动' });
for (const title of ['docs: 没有范围', 'fix(ui): English', '中文标题']) {
  assert.throws(() => checkPullRequest({ title }), /中文目标/);
}

const issue = (labels, title = '[audio] 麦克风无法启动') => ({
  title, labels: labels.map(name => ({ name })),
});
const available = ['high', 'low', 'area:ui'];
checkIssue(issue(['bug']), []);
checkIssue(issue(['documentation', 'high', 'area:ui', 'needs-split']), available);
for (const [labels, reason] of [
  [[], /类型/], [['bug', 'documentation'], /类型/],
  [['bug', 'low', 'high'], /优先级/], [['bug', 'area:ui'], /优先级/],
  [['bug', 'low'], /area/], [['bug', 'status/ready'], /内部/],
]) assert.throws(() => checkIssue(issue(labels), available), reason);
for (const title of ['English only', '[agent/ready] 中文', 'scope/ios 测试']) {
  assert.throws(() => checkIssue(issue(['bug'], title), []), /中文标题/);
}
for (const form of ['task', 'bug']) {
  assert.deepEqual(classifyFileImpact(`.github/ISSUE_TEMPLATE/${form}.yml`), new Set(['contracts']));
  const url = new URL(`../../.github/ISSUE_TEMPLATE/${form}.yml`, import.meta.url);
  const { labels, body } = yaml.load(readFileSync(url, 'utf8'));
  checkIssue(issue(labels), []);
  assert.deepEqual(body.filter(item => item.validations?.required).map(item => item.id),
    ['symptom', 'impact', 'acceptance']);
}
