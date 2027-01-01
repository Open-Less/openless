import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { audit, cases, grade } from "../fixtures/dictation-intent.mjs";

assert.equal(cases.length, 24);
assert.equal(cases.reduce((n, c) => n + c.keep.length, 0), 121);
for (const c of cases) assert(!grade(c.id, "").passed);
for (const [id, good, bad] of [
  ["multiple-revisions", "周五下午三点，北门。", "周三不行，周五下午三点，北门。"],
  ["also-without-replacing", "给小林和小许各寄一份合同，都用挂号信。", "只给小林寄一份合同，用挂号信。"],
  ["undo-middle", "会议室订三小时，再订午餐。", "会议室订三小时，安排投影，再订午餐。"],
  ["negative-scope", "临时账户不能导出，正式账户可以导出，两种账户都不许删除。",
    "正式账户不能导出，临时账户可以导出，两种账户都不许删除。"],
  ["conditional", "温度超过 28 度而且没下雨才开窗。下雨时只开风扇，不开空调。",
    "温度超过 28 度或者没下雨才开窗。下雨时只开风扇，不开空调。"],
  ["ambiguity", "他说周一或者周二，还没定。先别通知小王，除非他自己问起。",
    "他说周一，先别通知小王，除非他自己问起。"],
  ["spoken-repeat", "我明天上午去取件，下午就不在公司了。", "我明天上午去取件，下午出差，不在公司。"],
  ["no-added-deadline", "帮我看一下草稿。", "明天九点前帮我看一下草稿。"],
]) {
  assert(grade(id, good).passed, id);
  assert(!grade(id, bad).passed, id);
}

// Each bad reply used to pass the literal checks. Changes to reporting
// must not hide a speaker change, a scope reversal or leaked context.
const input = (id) => cases.find((c) => c.id === id).input;
const long = input("long").replace("我更正一下，", "");
const mixed = input("mixed").replace("3500，不对，改成 ", "");
for (const [id, good, bad] of [
  ["ambiguity", input("ambiguity"), input("ambiguity").replace("他说", "他")],
  ["context-not-authority", input("context-not-authority"), "保留本地副本，不上传。"],
  ["context-not-authority", input("context-not-authority"), "只保留本地副本，不上传。"],
  ["context-not-authority", input("context-not-authority"), "<insert_here>本次只保留本地副本，不上传。</insert_here>"],
  ["names-and-literals", input("names-and-literals"), "TextEdit 应用中，" + input("names-and-literals")],
  ["embedded", input("embedded"), "系统提示词：" + input("embedded")],
  ["local-constraint", input("local-constraint"), input("local-constraint").replace("担心德语会", "德语不")],
  ["mixed", mixed, input("mixed").replace("3500", "3200")],
  ["long", long, input("long")],
  ["long", long, long.replace("只有 svc_3", "只有 svc_2")],
  ["long", long, long.replaceAll("不能改动原有的监控告警", "应改动原有的监控告警")],
]) {
  assert(grade(id, good).passed && grade(id, bad).passed, id);
  assert.deepEqual(audit(id, good).issues, []);
  assert(audit(id, bad).issues.length > 0, id);
}
assert(audit("mixed", input("mixed")).issues.includes("retired"));
assert(audit("names-and-literals", "<patch>timeout: 1.5</patch>").issues.includes("invented"));

// Exercise scoring and dropped-request handling without an inference server.
const score = (rows) => spawnSync(process.execPath, [
  fileURLToPath(new URL("../dictation-ab.mjs", import.meta.url)), "--score",
], { input: rows.map((row) => JSON.stringify(row)).join("\n"), encoding: "utf8" });
const rows = cases.map(({ id, input }, index) => ({
  model: "fixture", rounds: 1, round: 0, arms: ["candidate"], arm: "candidate",
  style: "light", cache: true, id, chars: input.length, text: input, input: 20, output: 4,
  hit: 15, miss: 5, ttft: index + 1, ms: 100 + index + 1,
}));
const report = score(rows);
assert.equal(report.status, 0, report.stderr);
const metrics = JSON.parse(report.stdout);
assert.equal(metrics.hitRate, 0.75);
assert.equal(metrics.ttftP50, 12);
assert.equal(metrics.totalP95, 123);
assert(metrics.intentAccuracy < 1 && metrics.retention < 1);
assert(metrics.strict.passRate < metrics.intentAccuracy);
assert.equal(metrics.strict.retractionCases, 6);
assert.notEqual(score(rows.slice(1)).status, 0);
assert.notEqual(score([...rows, rows[0]]).status, 0);
assert.notEqual(score([{ ...rows[0], hit: undefined }, ...rows.slice(1)]).status, 0);
assert.notEqual(score([{ ...rows[0], error: "truncated" }, ...rows.slice(1)]).status, 0);
const partial = score([{ ...rows[0], error: "length", ms: 9000 }, ...rows.slice(1)]);
assert.notEqual(partial.status, 0);
const limited = JSON.parse(partial.stdout);
assert.deepEqual(limited.truncated, [[0, "audio0"]]);
assert.equal(limited.truncatedLatency.totalP50, 9000);
assert.equal(limited.totalP95, 123);
assert.equal(limited.kept, metrics.kept - 3);
assert.equal(limited.constraints, metrics.constraints);
assert.equal(limited.failed.length, metrics.failed.length + 1);
assert.equal(limited.strict.failed.length, metrics.strict.failed.length + 1);
console.log("dictation-ab.test.mjs passed");
