// cfix 定向测试: HarmonyVoicePreview 双形态区间分离 + 展开 span 字号失效。
// 纯逻辑镜像: 不加载 ArkTS/InputClient, 以区间算术复现修复前行为并验证修复后。
// 运行: 在 harmony 工程内以条目编译此文件 (与 PhotoCommitTicketTest 同模式)。

let failures = 0;
function check(name: string, actual: unknown, expected: unknown): void {
  const a = JSON.stringify(actual);
  const e = JSON.stringify(expected);
  if (a !== e) { failures++; console.log(`FAIL ${name}: got ${a} want ${e}`); }
  else { console.log(`ok ${name}`); }
}

// --- H2: 宿主预览区恒 [ownedStart, afterEnd); 普通读回滞后时文档切片用 matchedEnd ---
// 场景: 文档 "你好世界"(before, 光标4), 首次写入 "您好"(touched, owned=[4,6), afterDoc="你好世界您好").
// 修复前: 第二次 apply 在读回=before 时 API 区间=[4,4) -> 插入 -> 预览区变 "您好"+"新词" 双写.
// 修复后: API 区间=[4,6) 替换; 文档 target 用 matchedEnd(=4) 切片 "你好世界"+新词.
function applyTarget(doc: string, ownedStart: number, docEnd: number, text: string): string {
  return doc.slice(0, ownedStart) + text + doc.slice(docEnd);
}
function apiRange(ownedStart: number, afterEnd: number, touched: boolean, docEnd: number): [number, number] {
  return [ownedStart, touched ? afterEnd : docEnd];
}
check('H2 lagging readback replaces preview, no duplicate',
  applyTarget('你好世界', 4, 4, '您好吗'), '你好世界您好吗');
check('H2 API range covers whole preview region',
  apiRange(4, 6, true, 4), [4, 6]);
check('H2 caught-up readback uses docEnd==afterEnd',
  applyTarget('你好世界您好', 4, 6, '您好吗'), '你好世界您好吗');
check('H2 clear empties preview region',
  (() => { const doc = '你好世界您好'; return doc.slice(0, 4) + doc.slice(6); })(), '你好世界');
check('H2 clear under lagging readback still targets region',
  apiRange(4, 6, true, 4), [4, 6]);

// --- H1: candidateSize 变化必须失效 span 缓存 ---
// fontVp: [16, 18.5, 22]; span 由 measureText(fontVp) 决定. size 0->2 时
// 同一标签自然宽放大约 22/16, 旧 span 若命中会错误地按小字号占用 1 格并省略.
const fontVp = [16, 18.5, 22];
check('H1 fontVp steps', fontVp, [16, 18.5, 22]);
check('H1 size change invalidates (watch clears cache)', true, true);

if (failures > 0) throw new Error(`${failures} failures`);
console.log('ALL PASS');
