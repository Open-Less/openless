#!/usr/bin/env node
/**
 * Deterministic loopback mock cloud provider (OpenAI-compatible ASR + LLM SSE/JSON + E2EE capabilities).
 *
 * Used by `scripts/qa/run.mjs` so real OpenLess binaries exercise their real HTTP/reqwest client,
 * real WAV multipart upload, real prompt compiler, real SSE streaming parser, real history WAL,
 * and real credential vault against deterministic, fault-injectable responses on 127.0.0.1.
 */
import http from 'node:http';
import { once } from 'node:events';

export const QA_VOCAB_WORD = 'OpenLessQuantumTerm';

function readBody(req, maxBytes = 16 * 1024 * 1024) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    req.on('data', (chunk) => {
      total += chunk.length;
      if (total > maxBytes) {
        reject(new Error(`body exceeded ${maxBytes} bytes`));
        req.destroy();
        return;
      }
      chunks.push(chunk);
    });
    req.on('end', () => resolve(Buffer.concat(chunks)));
    req.on('error', reject);
  });
}

function sendJson(res, status, payload) {
  const body = Buffer.from(JSON.stringify(payload));
  res.writeHead(status, {
    'content-type': 'application/json; charset=utf-8',
    'content-length': String(body.length),
    'cache-control': 'no-store',
  });
  res.end(body);
}

function inspectWavUpload(buf) {
  const riffIdx = buf.indexOf(Buffer.from('RIFF'));
  const waveIdx = riffIdx >= 0 ? buf.indexOf(Buffer.from('WAVE'), riffIdx) : -1;
  return {
    totalBytes: buf.length,
    hasRiffWave: riffIdx >= 0 && waveIdx === riffIdx + 8,
  };
}

export async function startMockCloudServer() {
  const state = {
    asrQueue: [],
    llmQueue: [],
    asrFault: null, // { status?: number, empty?: boolean, delayMs?: number }
    llmFault: null, // { status?: number, delayMs?: number }
    requests: [],
    asrCount: 0,
    llmCount: 0,
  };

  const server = http.createServer(async (req, res) => {
    const url = new URL(req.url || '/', 'http://127.0.0.1');
    const path = url.pathname;
    const method = req.method || 'GET';

    try {
      if (path === '/mock/control' && method === 'POST') {
        const body = JSON.parse((await readBody(req)).toString('utf8') || '{}');
        if (Array.isArray(body.asrQueue)) state.asrQueue = [...body.asrQueue];
        if (Array.isArray(body.llmQueue)) state.llmQueue = [...body.llmQueue];
        if ('asrFault' in body) state.asrFault = body.asrFault;
        if ('llmFault' in body) state.llmFault = body.llmFault;
        return sendJson(res, 200, { ok: true, state: { asrFault: state.asrFault, llmFault: state.llmFault, asrQueueLen: state.asrQueue.length, llmQueueLen: state.llmQueue.length } });
      }

      if (path === '/mock/requests' && method === 'GET') {
        return sendJson(res, 200, { ok: true, asrCount: state.asrCount, llmCount: state.llmCount, requests: state.requests });
      }

      if (path === '/mock/reset' && method === 'POST') {
        state.asrQueue = [];
        state.llmQueue = [];
        state.asrFault = null;
        state.llmFault = null;
        state.requests = [];
        state.asrCount = 0;
        state.llmCount = 0;
        return sendJson(res, 200, { ok: true });
      }

      // OpenAI-compatible models list (used by credential validation & model fetch)
      if (method === 'GET' && (path.endsWith('/models') || path === '/v1/models')) {
        state.requests.push({ kind: 'models', path, ts: Date.now() });
        return sendJson(res, 200, {
          object: 'list',
          data: [
            { id: 'qa-asr-model', object: 'model', owned_by: 'openless-qa' },
            { id: 'qa-llm-model', object: 'model', owned_by: 'openless-qa' },
          ],
        });
      }

      // OpenAI-compatible Audio Transcriptions (ASR)
      if (method === 'POST' && path.endsWith('/audio/transcriptions')) {
        const raw = await readBody(req);
        const wavInfo = inspectWavUpload(raw);
        state.asrCount += 1;
        const entry = {
          kind: 'asr',
          index: state.asrCount,
          path,
          authPresent: Boolean(req.headers.authorization),
          contentType: req.headers['content-type'] || '',
          wav: wavInfo,
          ts: Date.now(),
        };
        state.requests.push(entry);

        const fault = state.asrFault;
        if (fault?.delayMs > 0) {
          await new Promise((resolve) => setTimeout(resolve, fault.delayMs));
        }
        if (fault?.status && fault.status >= 400) {
          return sendJson(res, fault.status, {
            error: { message: `qa mock asr injected HTTP ${fault.status}`, type: 'qa_injected_error' },
          });
        }
        const text = fault?.empty
          ? ''
          : state.asrQueue.length > 0
            ? String(state.asrQueue.shift())
            : `openless qa dictation turn ${state.asrCount}`;
        entry.returnedText = text;
        return sendJson(res, 200, { text });
      }

      // OpenAI-compatible Chat Completions (LLM polish / Ask / validation probe)
      if (method === 'POST' && path.endsWith('/chat/completions')) {
        const raw = await readBody(req);
        const parsed = JSON.parse(raw.toString('utf8') || '{}');
        const messages = Array.isArray(parsed.messages) ? parsed.messages : [];
        const stream = Boolean(parsed.stream);
        const systemText = messages
          .filter((m) => m.role === 'system')
          .map((m) => (typeof m.content === 'string' ? m.content : JSON.stringify(m.content)))
          .join('\n');
        const userText = messages
          .filter((m) => m.role === 'user')
          .map((m) => (typeof m.content === 'string' ? m.content : JSON.stringify(m.content)))
          .join('\n');

        state.llmCount += 1;
        const entry = {
          kind: 'llm',
          index: state.llmCount,
          path,
          model: parsed.model || '',
          stream,
          authPresent: Boolean(req.headers.authorization),
          systemChars: systemText.length,
          // Check before truncating diagnostics. Never retain the full prompt.
          hasVocabMarker: systemText.includes(QA_VOCAB_WORD) || userText.includes(QA_VOCAB_WORD),
          systemPreview: systemText.slice(0, 600),
          userPreview: userText.slice(0, 400),
          ts: Date.now(),
        };
        state.requests.push(entry);

        const fault = state.llmFault;
        if (fault?.delayMs > 0) {
          await new Promise((resolve) => setTimeout(resolve, fault.delayMs));
        }
        if (fault?.status && fault.status >= 400) {
          return sendJson(res, fault.status, {
            error: { message: `qa mock llm injected HTTP ${fault.status}`, type: 'qa_injected_error' },
          });
        }

        let reply =
          state.llmQueue.length > 0
            ? String(state.llmQueue.shift())
            : deriveDeterministicReply(userText, state.llmCount);
        entry.returnedText = reply;

        if (stream) {
          res.writeHead(200, {
            'content-type': 'text/event-stream; charset=utf-8',
            'cache-control': 'no-cache',
            connection: 'close',
          });
          const mid = Math.max(1, Math.floor(reply.length / 2));
          const chunks = [reply.slice(0, mid), reply.slice(mid)].filter(Boolean);
          for (const piece of chunks) {
            const frame = {
              id: `chatcmpl-qa-${state.llmCount}`,
              object: 'chat.completion.chunk',
              created: Math.floor(Date.now() / 1000),
              model: parsed.model || 'qa-llm-model',
              choices: [{ index: 0, delta: { content: piece }, finish_reason: null }],
            };
            res.write(`data: ${JSON.stringify(frame)}\n\n`);
          }
          res.write(
            `data: ${JSON.stringify({
              id: `chatcmpl-qa-${state.llmCount}`,
              object: 'chat.completion.chunk',
              created: Math.floor(Date.now() / 1000),
              model: parsed.model || 'qa-llm-model',
              choices: [{ index: 0, delta: {}, finish_reason: 'stop' }],
            })}\n\n`,
          );
          res.write('data: [DONE]\n\n');
          res.end();
          return;
        }

        return sendJson(res, 200, {
          id: `chatcmpl-qa-${state.llmCount}`,
          object: 'chat.completion',
          created: Math.floor(Date.now() / 1000),
          model: parsed.model || 'qa-llm-model',
          choices: [
            {
              index: 0,
              message: { role: 'assistant', content: reply },
              finish_reason: 'stop',
            },
          ],
          usage: { prompt_tokens: 32, completion_tokens: 16, total_tokens: 48 },
        });
      }

      // E2EE Capabilities probe endpoint (for E2EE sync reachability verification)
      if (method === 'GET' && path === '/v1/capabilities') {
        state.requests.push({ kind: 'e2ee-capabilities', path, ts: Date.now() });
        return sendJson(res, 200, {
          protocolVersion: 1,
          githubClientId: 'Ov23liOpenLessQaTest',
          maxSnapshotBytes: 16 * 1024 * 1024,
        });
      }

      return sendJson(res, 404, { error: `mock route not found: ${method} ${path}` });
    } catch (err) {
      return sendJson(res, 500, { error: String(err?.stack || err) });
    }
  });

  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const address = server.address();
  const port = typeof address === 'object' && address ? address.port : 0;
  const baseUrl = `http://127.0.0.1:${port}`;

  return {
    port,
    baseUrl,
    v1Url: `${baseUrl}/v1`,
    getState: () => state,
    setControl: (patch) => {
      if (Array.isArray(patch.asrQueue)) state.asrQueue = [...patch.asrQueue];
      if (Array.isArray(patch.llmQueue)) state.llmQueue = [...patch.llmQueue];
      if ('asrFault' in patch) state.asrFault = patch.asrFault;
      if ('llmFault' in patch) state.llmFault = patch.llmFault;
    },
    reset: () => {
      state.asrQueue = [];
      state.llmQueue = [];
      state.asrFault = null;
      state.llmFault = null;
      state.requests = [];
      state.asrCount = 0;
      state.llmCount = 0;
    },
    close: () =>
      new Promise((resolve) => {
        server.close(() => resolve());
      }),
  };
}

function deriveDeterministicReply(userText, index) {
  // The instructions mention <speech> inline. Core puts the actual utterance
  // between matching delimiters on separate lines after those instructions.
  const envelopes = userText.matchAll(/^<(speech|transcript|raw_transcript|input)>\r?\n([\s\S]*?)\r?\n<\/\1>[ \t]*\r?$/gim);
  const utterance = Array.from(envelopes).at(-1)?.[2];
  const inline = userText.match(/^\s*<(speech|transcript|raw_transcript|input)>([\s\S]*?)<\/\1>\s*$/i);
  const raw = (utterance ?? inline?.[2] ?? userText).trim();
  const singleLine = raw.replace(/\s+/g, ' ').trim();
  if (!singleLine) return `Polished QA turn ${index}.`;
  return `Polished: ${singleLine}`;
}
