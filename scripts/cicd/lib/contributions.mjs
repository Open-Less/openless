import { readFileSync } from 'node:fs';

const typeLabels = new Set(['bug', 'enhancement', 'documentation']);
const priorities = new Set(['critical', 'high', 'medium', 'low']);
const privatePrefix = /^(?:status|agent|scope|kind)\//i;
const han = /\p{Script=Han}/u;

export function checkPullRequest({ title }) {
  if (!/^[a-z][a-z0-9-]*\([^()\s]+\):\s+.*\p{Script=Han}/u.test(title)) {
    throw new Error('请使用 type(scope): 中文目标，例如 docs(infra): 补齐构建说明');
  }
}

export function checkIssue({ title, labels }, available) {
  if (!han.test(title) || privatePrefix.test(title.replace(/^\s*\[?/, ''))) {
    throw new Error('请使用中文标题，去掉内部状态前缀');
  }
  const selected = labels.map(label => label.name.toLowerCase());
  if (selected.some(name => privatePrefix.test(name))) throw new Error('请移除内部标签');
  if (selected.filter(name => typeLabels.has(name)).length !== 1) {
    throw new Error('请选择一个类型标签 bug、enhancement 或 documentation');
  }
  if (available.some(name => priorities.has(name)) && selected.filter(name => priorities.has(name)).length !== 1) {
    throw new Error('请选择一个优先级标签');
  }
  const area = name => name.startsWith('area:');
  if (available.some(area) && !selected.some(area)) throw new Error('请至少选择一个 area 标签');
}

if (import.meta.main) {
  const event = JSON.parse(readFileSync(process.env.GITHUB_EVENT_PATH, 'utf8'));
  if (event.pull_request) checkPullRequest(event.pull_request);
  else checkIssue(event.issue, readFileSync(0, 'utf8').toLowerCase().split(/\r?\n/));
}
