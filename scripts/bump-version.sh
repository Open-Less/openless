#!/usr/bin/env bash
# Keep the frontend, standalone desktop hosts and Android shell in sync.
set -euo pipefail

NEW="${1:-}"
if ! [[ "$NEW" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "用法: $0 <X.Y.Z>" >&2
  exit 1
fi

cd "$(dirname "$0")/../openless-all"
node - "$NEW" << 'JS'
const { readFileSync, writeFileSync } = require('node:fs');
const version = process.argv[2];

// Resolve and validate all package entries before writing any file. A root
// package version change does not require resolving dependency versions again.
const updates = new Map();
function update(path, edit) {
  updates.set(path, edit(readFileSync(path, 'utf8')));
}
function replaceOne(text, pattern, replacement, path) {
  if ([...text.matchAll(pattern)].length !== 1) throw new Error(`Expected one version entry in ${path}`);
  return text.replace(pattern, replacement);
}
for (const path of ['app/package.json', 'app/package-lock.json']) {
  update(path, (text) => {
    const data = JSON.parse(text);
    data.version = version;
    if (path.endsWith('package-lock.json')) data.packages[''].version = version;
    return JSON.stringify(data, null, 2) + '\n';
  });
}
for (const [platform, name] of [['macos', 'openless-macos'], ['windows', 'openless-windows'], ['app', 'openless']]) {
  const host = `${platform}/src-tauri`;
  const configs = ['tauri.conf.json'];
  if (platform === 'macos') configs.push('tauri.dev.conf.json', 'tauri.trial.conf.json');
  for (const filename of configs) {
    const config = `${host}/${filename}`;
    update(config, (text) => replaceOne(text, /^(  "version": )"[^"]+"/gm, `$1"${version}"`, config));
  }
  for (const [filename, header] of [['Cargo.toml', '[package]'], ['Cargo.lock', '[[package]]']]) {
    const path = `${host}/${filename}`;
    update(path, (text) => {
      const prefix = `${header}\nname = "${name}"\n`;
      const start = text.indexOf(prefix);
      if (start < 0 || text.indexOf(prefix, start + prefix.length) >= 0) throw new Error(`Expected ${name} in ${path}`);
      const before = text.slice(0, start);
      const rest = text.slice(start);
      const nextSection = rest.indexOf('\n[', prefix.length);
      const entryEnd = nextSection < 0 ? rest.length : nextSection;
      const entry = replaceOne(rest.slice(0, entryEnd), /^version = "[^"]+"$/gm, `version = "${version}"`, path);
      return before + entry + rest.slice(entryEnd);
    });
  }
}
for (const [path, text] of updates) writeFileSync(path, text);
console.log(`✓ 全部一致：${version}`);
JS

node app/scripts/desktop-version-contract.test.mjs "$NEW"
