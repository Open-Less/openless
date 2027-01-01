// No network by default. --local PORT uses a loopback llama-server; --run is
// a paid DeepSeek run with a key read from stdin. Both send fixed fixtures only.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { performance } from "node:perf_hooks";
import { createInterface } from "node:readline";
import { Readable } from "node:stream";
import { parseArgs } from "node:util";
import { audit, cases, grade } from "./fixtures/dictation-intent.mjs";

function percentile(rows, field, p) {
  const values = rows.map((row) => row[field]).sort((a, b) => a - b);
  return values[Math.ceil(values.length * p / 100) - 1];
}

function latency(rows) {
  return {
    ttftP50: percentile(rows, "ttft", 50), ttftP95: percentile(rows, "ttft", 95),
    totalP50: percentile(rows, "ms", 50), totalP95: percentile(rows, "ms", 95),
  };
}

function summarize(rows) {
  const failed = [], forbidden = [];
  const strict = { failed: [], issues: [], retractionCases: 0 };
  let kept = 0, constraints = 0;
  for (const row of rows) {
    const result = grade(row.id, row.text);
    const { issues, hasRetraction } = audit(row.id, row.text);
    if (hasRetraction) strict.retractionCases++;
    if (issues.length) strict.issues.push([row.round, row.id, issues]);
    if (row.error || !result.passed || issues.length) strict.failed.push([row.round, row.id]);
    // Never credit partial text, even if every expected word came first.
    if (!row.error) kept += result.total - result.missing.length;
    constraints += result.total;
    if (row.error || !result.passed) failed.push([row.round, row.id]);
    if (result.banned.length) forbidden.push([row.round, row.id]);
  }
  const sum = (key) => rows.reduce((total, row) => total + row[key], 0);
  const complete = rows.filter((row) => !row.error);
  const truncated = rows.filter((row) => row.error === "length");
  return {
    n: rows.length, failed, forbidden, intentAccuracy: 1 - failed.length / rows.length,
    strict: { ...strict, passRate: 1 - strict.failed.length / rows.length },
    kept, constraints, retention: kept / constraints,
    chars: sum("chars"), tokens: sum("input"), cached: sum("hit"), hitRate: sum("hit") / sum("input"),
    requestsWithHits: rows.filter((row) => row.hit > 0).length,
    coldStarts: rows.filter((row) => row.coldStart).length,
    output: sum("output"), ...latency(complete),
    truncated: truncated.map((row) => [row.round, row.id]),
    truncatedLatency: truncated.length ? latency(truncated) : undefined,
  };
}

function score(rows) {
  const { rounds, arms, model, style, cache } = rows[0];
  const plan = { rounds, arms, model, style, cache };
  assert(Number.isInteger(rounds) && rounds > 0 && new Set(arms).size === arms.length && arms.length && model);
  const groups = new Map(arms.map((arm) => [arm, []]));
  const seen = new Set();
  for (const row of rows) {
    for (const [key, value] of Object.entries(plan)) assert.deepEqual(row[key], value);
    const key = [row.arm, row.id, row.round].join("/");
    assert(!seen.has(key), "duplicate " + key);
    seen.add(key);
    assert(Number.isInteger(row.round) && row.round >= 0 && row.round < rounds);
    assert(!row.error || row.error === "length", key + " failed: " + row.error);
    assert([row.input, row.hit, row.miss, row.output, row.chars].every(Number.isSafeInteger));
    assert(Number.isFinite(row.ms) && Number.isFinite(row.ttft) && row.chars > 0);
    assert(row.text.trim() && row.ms >= row.ttft && row.ttft >= 0);
    assert(row.input > 0 && row.output > 0 && row.hit >= 0 && row.hit <= row.input);
    assert.equal(row.hit + row.miss, row.input);
    if (row.coldStart) assert.equal(row.hit, 0);
    groups.get(row.arm).push(row);
  }
  for (const [arm, group] of groups) {
    assert.equal(group.length, cases.length * rounds, "incomplete " + arm);
  }
  for (const [arm, group] of groups) {
    const byRound = Array.from({ length: rounds }, (_, r) =>
      summarize(group.filter((row) => row.round === r)));
    const warm = group.filter((row) => row.coldStart === false);
    const cold = group.filter((row) => row.coldStart);
    console.log(JSON.stringify({
      model, style, arm, cache, ...summarize(group), byRound,
      warm: warm.length ? summarize(warm) : undefined,
      cold: cold.length ? summarize(cold) : undefined,
    }));
  }
}

function compose(binary, style, c) {
  const result = spawnSync(binary, [], {
    input: JSON.stringify({ speech: c.input, mode: style, before: c.before }),
    encoding: "utf8", env: { PATH: process.env.PATH },
  });
  assert.equal(result.status, 0, "style_probe failed: " + result.stderr);
  const messages = result.stdout.split("\0");
  assert.equal(messages.length, 2);
  const [system, user] = messages;
  assert(system && user.includes("<speech>\n" + c.input + "\n</speech>"));
  if (c.before) assert(user.includes("<before>" + c.before + "</before>"));
  return [{ role: "system", content: system }, { role: "user", content: user }];
}

// Both removals start from the exact request sent in the candidate arm.
function ablate(messages, arm) {
  let [{ content: system }, { content: user }] = messages;
  if (arm === "no-intent") {
    assert.equal(system.match(/^- 意图：/gm)?.length, 1);
    system = system.replace(/^- 意图：[^\n]+\n/m, "");
  }
  if (arm === "no-anchor") {
    const end = user.indexOf("</speech>") + "</speech>".length;
    assert(end > "</speech>".length && user.slice(end).trim());
    user = user.slice(0, end);
  }
  return [{ role: "system", content: system }, { role: "user", content: user }];
}

async function stream(url, headers, body, local) {
  const start = performance.now();
  const resp = await fetch(url, {
    method: "POST", headers, body, redirect: "error", signal: AbortSignal.timeout(local ? 240000 : 90000),
  });
  if (!resp.ok) throw new Error("HTTP " + resp.status);
  const reader = createInterface({ input: Readable.fromWeb(resp.body), crlfDelay: Infinity });
  let first, text = "", usage, finish, model, timings, done = false;
  for await (const line of reader) {
    if (!line.startsWith("data:")) continue;
    const data = line.slice(5).trim();
    if (data === "[DONE]") {
      done = true;
      break;
    }
    const obj = JSON.parse(data);
    const part = obj.choices?.[0];
    if (part?.delta?.content) {
      first ??= performance.now();
      text += part.delta.content;
    }
    usage = obj.usage ?? usage;
    model = obj.model ?? model;
    timings = obj.timings ?? timings;
    finish = part?.finish_reason ?? finish;
  }
  const ms = performance.now() - start;
  assert(done && first && text.trim() && model && usage, "incomplete: " + finish);
  assert(finish === "stop" || finish === "length", "unexpected finish: " + finish);
  const { prompt_tokens: input, completion_tokens: output } = usage;
  const hit = local ? usage.prompt_tokens_details?.cached_tokens : usage.prompt_cache_hit_tokens;
  const miss = local ? timings?.prompt_n : usage.prompt_cache_miss_tokens;
  assert(Number.isInteger(hit) && Number.isInteger(miss) && hit + miss === input,
    "missing or inconsistent cache accounting " + JSON.stringify({ usage, timings }));
  return { model, ttft: first - start, ms, input, output, hit, miss, text,
    error: finish === "length" ? finish : undefined,
    prefillMs: timings?.prompt_ms, decodeMs: timings?.predicted_ms };
}

const { positionals, values } = parseArgs({
  allowPositionals: true,
  options: {
    score: { type: "boolean" }, run: { type: "boolean" }, ablate: { type: "boolean" },
    local: { type: "string" }, rounds: { type: "string" }, cold: { type: "boolean" },
    style: { type: "string", default: "light" },
  },
});
if (values.score) {
  assert(!values.run && !values.local);
  const rows = readFileSync(0, "utf8").trim().split("\n").map((s) => JSON.parse(s));
  score(rows);
  if (rows.some((row) => row.error)) process.exitCode = 1;
} else {
  await compare();
}

async function compare() {
  const [candidate, baseline, prototype] = positionals;
  assert(candidate && positionals.length <= 3, "provide candidate and optional baseline and prototype probes");
  assert(!prototype || !values.run, "additional prototypes are for offline or loopback runs only");
  const { local, style } = values;
  assert(["light", "structured", "formal", "intent"].includes(style));
  assert(!(local && values.run) && (!values.cold || local));
  const rounds = Number(values.rounds ?? (local ? 1 : 2));
  assert(Number.isInteger(rounds) && rounds > 0);
  const arms = ["candidate"];
  if (baseline) arms.push("baseline");
  if (prototype) arms.push("prototype");
  if (values.ablate) arms.push("no-intent", "no-anchor");
  const prompts = new Map();
  for (const arm of arms) {
    const binary = { candidate, baseline, prototype }[arm];
    const entries = cases.map((c) => [c.id, binary
      ? compose(binary, style, c)
      : ablate(prompts.get("candidate").get(c.id), arm),
    ]);
    assert.equal(new Set(entries.map(([, messages]) => messages[0].content)).size,
      1, "unstable system prefix");
    prompts.set(arm, new Map(entries));
  }
  if (!local && !values.run) {
    console.log("Offline prompt checks passed", cases.length, style, arms);
    return;
  }

  const headers = { "Content-Type": "application/json" };
  let url, model;
  if (local) {
    assert(/^[1-9]\d{0,4}$/.test(local) && Number(local) <= 65535);
    url = "http://127.0.0.1:" + local + "/v1/chat/completions";
    model = "local";
  } else {
    assert(!process.stdin.isTTY, "supply the API key via a pipe");
    const key = readFileSync(0, "utf8").trim();
    assert(key && !/\s/.test(key), "expected a single API key");
    headers.Authorization = "Bearer " + key;
    model = process.env.OPENLESS_BENCH_MODEL ?? "deepseek-flash";
    assert(["deepseek-flash", "deepseek-v4-pro"].includes(model));
    url = "https://api.deepseek.com/chat/completions";
  }

  // Local runs share one slot. Use a fresh prefix for each arm and rotate
  // order between rounds. Remote runs can interleave arms on every example.
  const cache = !values.cold;
  for (let round = 0; round < rounds; round++) {
    for (let i = 0; i < arms.length * cases.length; i++) {
      const block = Math.floor(i / cases.length);
      const index = local ? i % cases.length : Math.floor(i / arms.length);
      const c = cases[(index + round) % cases.length];
      const arm = arms[((local ? block : i + index) + round) % arms.length];
      const messages = prompts.get(arm).get(c.id);
      const chars = messages.reduce((sum, m) => sum + [...m.content].length, 0);
      const payload = JSON.stringify({
        model, messages, temperature: 0, max_tokens: 850, stream: true,
        stream_options: { include_usage: true },
        ...(local ? { seed: 1753, id_slot: 0, cache_prompt: cache && index > 0,
          chat_template_kwargs: { enable_thinking: false } } : { thinking: { type: "disabled" } }),
      });
      const promptSha256 = createHash("sha256").update(JSON.stringify(messages)).digest("hex");
      const row = { rounds, arms, style, cache, round, arm, id: c.id, chars, promptSha256,
        coldStart: local ? !cache || index === 0 : undefined };
      try {
        const result = await stream(url, headers, payload, local);
        if (row.coldStart) assert.equal(result.hit, 0, "cold request reused tokens");
        console.log(JSON.stringify({ ...row, ...result }));
        if (result.error) {
          console.error(arm + "/" + c.id + " hit the output limit");
          process.exitCode = 1;
        }
      } catch (error) {
        console.log(JSON.stringify({ ...row, error: error.message }));
        throw error;
      }
    }
  }
}
