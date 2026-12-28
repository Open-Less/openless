import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { REPO_ROOT } from '../cicd/lib/context.mjs';

// Exercise the same temporary ES module that the desktop command hands to DSH.
const dir = mkdtempSync(join(tmpdir(), 'openless-dsh-'));
const output = join(dir, 'events.ndjson');
const plugin = join(dir, 'dsh-events.mjs');
const previous = { DSH_EVENTS_OUT: process.env.DSH_EVENTS_OUT, DSH_EVENTS_RAW: process.env.DSH_EVENTS_RAW };
try {
  const source = readFileSync(join(REPO_ROOT, 'vendor/dsh-events/index.js'), 'utf8');
  const license = readFileSync(join(REPO_ROOT, 'vendor/dsh-events/LICENSE'), 'utf8');
  assert.ok(source.includes(license.trimEnd().split('\n').map(line => ('// ' + line).trimEnd()).join('\n')));
  writeFileSync(plugin, source);
  process.env.DSH_EVENTS_OUT = output;
  process.env.DSH_EVENTS_RAW = '1';
  const { apply, name, SCHEMA_VERSION } = await import(pathToFileURL(plugin).href);
  assert.equal(SCHEMA_VERSION, 1);
  assert.equal(name, 'dsh-events');
  let onEvent;
  apply({ on(topic, handler) {
    assert.equal(topic, 'session/event');
    onEvent = handler;
  } });
  const send = (type, data = {}) => onEvent({ id: 'test' }, { type, data, time: 10 });
  send('sandbox/mode', { mode: 'test' });
  send('turn/start', { turn: 0 });
  send('tool/call', { callId: 'a', name: 'inspect', arguments: { kind: 'fixture' } });
  send('tool/result', { callId: 'a', result: 'omitted tool output' });
  send('assistant/chunk', { chunk: { type: 'text-delta', text: 'hello' } });
  send('assistant/chunk', { chunk: { type: 'reasoning-delta', text: 'omitted private stream' } });
  send('turn/end', { turn: 0, reason: { kind: 'completed' } });
  const bytes = readFileSync(output, 'utf8');
  assert.doesNotMatch(bytes, /omitted/);
  const rows = bytes.trimEnd().split('\n').map(line => JSON.parse(line));
  assert.deepEqual(rows.map(row => row.type), ['session.start', 'guard', 'turn.start', 'tool.call', 'text.delta', 'turn.end']);
  assert.equal(rows[4].text, 'hello');
  assert.equal(rows[5].ok, true);
} finally {
  for (const [key, value] of Object.entries(previous)) {
    if (value === undefined) delete process.env[key];
    else process.env[key] = value;
  }
  rmSync(dir, { recursive: true, force: true });
}
