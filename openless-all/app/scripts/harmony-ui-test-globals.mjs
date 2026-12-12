// Shared dependency injection for page-controller tests that omit ArkUI builders.
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';
const root = new URL('../../harmony/entry/src/main/ets/', import.meta.url);
const kit = readFileSync(new URL('components/Kit.ets', root), 'utf8');
const press = kit.slice(kit.indexOf('export class PressFeedback'), kit.indexOf('/** Section heading inside a card. */'));
const login = readFileSync(new URL('data/LoginSession.ets', root), 'utf8');
const snapshot = login.slice(login.indexOf('export class LoginSnapshot'), login.indexOf('/** Process-wide'));
const exports = {};
vm.runInNewContext(ts.transpileModule(snapshot + press, { compilerOptions: {
  target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS,
} }).outputText, { exports });
export function navigationGlobals(Store = { put() {} }, AppStorage = { get() {} }) {
  const exports = {};
  const source = readFileSync(new URL('components/Nav.ets', root), 'utf8').replace(/^import .*;\n/gm, '');
  vm.runInNewContext(ts.transpileModule(source, { compilerOptions: {
    target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS,
  } }).outputText, { exports, Store, AppStorage, Layout: { isWide: (bp) => bp === 'lg' || bp === 'xl' } });
  return exports;
}
export const uiTestGlobals = {
  ...navigationGlobals(),
  ...exports,
  // Unrelated page tests do not own OAuth timers; the real process controller
  // is exercised independently in harmony-login-session.test.mjs.
  LoginSession: { resume: async () => {}, start: async () => {}, cancel: async () => {}, signedOut() {} },
};
