import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';

// Execute the real production policy for InputSession/Panel extraction harnesses.
export const frontendPolicy = {};
vm.runInNewContext(ts.transpileModule(readFileSync(new URL(
  '../../harmony/entry/src/main/ets/inputmethod/FrontendPolicy.ts', import.meta.url), 'utf8'), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText, { exports: frontendPolicy });
