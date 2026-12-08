import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';
const root = new URL('../../harmony/entry/src/main/ets/', import.meta.url);
function load(path, globals = {}) {
  const exports = {};
  const source = readFileSync(new URL(path, root), 'utf8').replace(/^import .*;\n/gm, '');
  const js = ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } }).outputText;
  vm.runInNewContext(js, { exports, ...globals });
  return exports;
}
export const MODEL_COPY = load('common/ModelCopy.ets').MODEL_COPY;
export const I18n = load('common/I18n.ets', { MODEL_COPY }).I18n;
export const ModelConfiguration = load('data/ModelConfiguration.ets', { url: { URL } }).ModelConfiguration;
export function descriptor(kind, providerType) {
  const auth = { volcengine: 'volcengine', iflytek: 'xfyun', 'tencent-cloud': 'tencent_cloud',
    lmstudio: 'endpoint_model_optional_api_key', openai: 'api_key_unless_custom_endpoint' };
  return { kind, providerType, authRequirement: auth[providerType] ?? 'api_key',
    defaultEndpoint: providerType === 'lmstudio' ? 'http://localhost:1234/v1' : 'https://api.fixture.invalid/v1',
    defaultModel: providerType === 'lmstudio' ? null : 'fixture-model' };
}
