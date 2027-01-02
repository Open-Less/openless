// Node >= 22.13. Optional argument: original ImeInkTemplates.ets for differential timing.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";

async function load(path) {
  const source = readFileSync(path, "utf8") + "\nexport { INK_TEMPLATES };";
  return import("data:text/javascript;base64," + Buffer.from(stripTypeScriptTypes(source)).toString("base64"));
}
const { INK_TEMPLATES, templateInkCandidates: match } = await load(
  new URL("../entry/src/main/ets/inputmethod/ImeInkTemplates.ets", import.meta.url));
const cases = [], adjacent = [];
for (const [glyph, flat] of INK_TEMPLATES) {
  const ink = [[]];
  for (const [x, y] of flat) {
    if (y === undefined) ink.push([]);
    else ink.at(-1).push({ x, y });
  }
  assert.equal(match(ink)[0], glyph);
  for (let i = 1; ink.length >= 3 && i < ink.length; i++) {
    adjacent.push([glyph, ink.toSpliced(i - 1, 2, ink[i], ink[i - 1])]);
  }
  cases.push(ink, ink.toReversed(), ink.map(s => s.toReversed()), [ink.flat()]);
  for (let i = 0; i < ink.length; i++) {
    const [a, b] = ink[i];
    const mid = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
    cases.push(ink.toSpliced(i, 1, [a, mid], [mid, ...ink[i].slice(1)]));
  }
}
let seed = 12345;
const random = () => (seed = Math.imul(seed, 1664525) + 1013904223 >>> 0) / 2 ** 32;
for (let n = 0; n < 300; n++) {
  cases.push(Array.from({ length: n % 6 + 1 }, () =>
    Array.from({ length: 1 + Math.floor(random() * 32) }, () => ({ x: random(), y: random() }))));
}
const expected = cases.map(match);
for (let i = cases.length - 1; i >= 0; i--) assert.deepEqual(match(cases[i]), expected[i]);
console.log(`${cases.length} deterministic traces; ${INK_TEMPLATES.length} exact top-1`);
// Independent sketches in a 100-unit pad; not generated from the template table.
// Cycle the starting stroke (not an adjacent swap) and vary slant and width.
const sketches = [
  ["木", [[15,41,46,38,82,35],[52,11,49,57,47,92],[46,40,33,61,9,80],[51,42,68,65,91,77]]],
  ["大", [[14,44,48,41,86,39],[55,12,49,50,34,74,12,88],[49,45,65,70,89,86]]],
  ["日", [[24,14,25,53,24,87],[24,16,74,12,75,84],[27,51,69,48],[25,85,76,83]]],
  ["王", [[20,20,78,16],[26,49,74,47],[51,19,48,82],[10,84,55,81,89,81]]],
  ["三", [[20,23,76,19],[27,51,71,49],[11,82,54,79,90,80]]],
  ["川", [[25,16,24,56,19,74,11,85],[50,20,49,76],[78,12,79,56,78,90]]],
  ["上", [[44,13,42,80],[44,46,76,43],[10,82,55,80,91,79]]],
  ["下", [[12,23,49,21,88,19],[51,23,50,86],[58,46,72,55,77,64]]],
  ["口", [[18,23,20,81],[19,24,81,20,78,79],[20,81,78,78]]],
  ["工", [[21,21,78,17],[51,21,50,81],[11,83,89,80]]],
  ["土", [[23,43,73,39],[50,13,49,82],[12,84,86,81]]],
];
const standard = [], holdout = [];
for (const [glyph, paths] of sketches) {
  for (const tilt of [-0.09, 0, 0.12]) {
    const ink = paths.map(path => Array.from({ length: path.length / 2 }, (_, i) => ({
      x: (50 + (path[2*i] - 50) * (1 - tilt) + tilt * (path[2*i+1] - 50)) / 100,
      y: path[2*i+1] / 100,
    })));
    standard.push([glyph, ink]);
    for (let start = 1; start < ink.length; start++) {
      holdout.push([glyph, ink.slice(start).concat(ink.slice(0, start))]);
    }
  }
}
const hits = (fn, rows) => rows.filter(([glyph, ink]) => fn(ink)[0] === glyph).length;
const suites = { adjacent, standard, holdout };
for (const [name, rows] of Object.entries(suites)) console.log(name, "top-1", hits(match, rows), "/", rows.length);
assert.equal(hits(match, adjacent), adjacent.length);
assert.equal(hits(match, holdout), holdout.length);
assert.ok(hits(match, standard) >= 32);
if (process.argv[2]) {
  const { templateInkCandidates: before } = await load(process.argv[2]);
  for (const [name, rows] of Object.entries(suites)) {
    console.log("baseline", name, hits(before, rows), "/", rows.length);
    for (const [glyph, ink] of rows) {
      if (before(ink)[0] === glyph) assert.equal(match(ink)[0], glyph);
    }
  }
  for (const [i, ink] of cases.entries()) {
    const prior = before(ink);
    for (const text of prior) assert.ok(expected[i].includes(text));
    if (ink.length < 3 || ink.length > 4) assert.deepEqual(expected[i], prior);
  }
  const randomCases = cases.slice(-300);
  console.log("random traces newly accepted", randomCases.filter(ink => !before(ink).length && match(ink).length).length);
  const times = [[], []];
  for (let round = 0; round < 13; round++) {
    for (const i of round % 2 ? [1, 0] : [0, 1]) {
      const fn = [before, match][i];
      const start = performance.now();
      for (const ink of cases) fn(ink);
      if (round >= 2) times[i].push((performance.now() - start) * 1000 / cases.length);
    }
  }
  console.log("median batch us/trace before, after:",
    times.map(t => t.sort((a, b) => a - b)[5]));
}
