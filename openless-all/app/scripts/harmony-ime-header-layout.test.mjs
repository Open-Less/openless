#!/usr/bin/env node
/**
 * 鸿蒙输入法：固定 64vp 头部 + 键字形按行高 clamp 的 Node 契约测试。
 *
 * 设计：不从测试里复制一份公式，而是从真实 Panel 源文件抽取
 * `// @harmony-header-geometry` 标记块（纯函数，无 ArkUI 依赖），在 Node 中执行；
 * 再对关键 builder 的固定分区做结构性断言。这样 Panel 改错公式/分区时测试会失败。
 *
 * 约束（与 task 一致）：
 * - 只读源文件，不修改任何别的测试断言；
 * - 不跑 Hvigor/SDK 全包、不连设备；
 * - 仅使用既有 ArkUI API（Text/Row/Column/height/fontSize/layoutWeight），API 23 兼容。
 */
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const PANEL = fileURLToPath(
  new URL('../../harmony/entry/src/main/ets/pages/InputMethodPanel.ets', import.meta.url),
);
const source = readFileSync(PANEL, 'utf8');

// ---------------------------------------------------------------------------
// 1) 抽取真实纯几何 policy 并在 Node 执行（非复制品）
// ---------------------------------------------------------------------------
const begin = source.indexOf('// @harmony-header-geometry begin');
const end = source.indexOf('// @harmony-header-geometry end');
assert.ok(begin >= 0 && end > begin, 'Panel.ets 必须保留 @harmony-header-geometry 纯函数标记块');

const block = source
  .slice(begin, end)
  .replace(/export /g, '')
  .replace(/: number\[\]/g, '')
  .replace(/: number/g, '')
  .replace(/: boolean/g, '');
const geometry = new Function(
  `${block}\nreturn { headerPartition, modeControlWidth, glyphPrimarySize, glyphSecondarySize, glyphFunctionSize };`,
)();

// 固定头部分区：有/无编码都是64 = 状态20 + 导航/候选44，不随内容变化。
const partition = geometry.headerPartition();
assert.equal(partition.length, 3);
const [header, hint, body] = partition;
assert.equal(header, 64, '头部固定64vp，编码/状态不挤占主体');
assert.equal(hint, 20, '编码/状态槽固定20vp');
assert.equal(body, 44, '导航与候选主体固定44vp');
assert.equal(hint + body, header, '头部总高不得双加/漏加');
assert.deepEqual(geometry.headerPartition(), partition, 'headerPartition 必须是纯函数（幂等）');
for (let width = 160; width <= 1200; width++) {
  const sides = width >= 360 ? 200 : width >= 300 ? 88 : 68;
  assert.ok(geometry.modeControlWidth(width) + sides <= width, `navigation overflow at ${width}vp`);
  assert.ok(geometry.modeControlWidth(width) >= 90, 'three mode labels retain usable width');
}

// ---------------------------------------------------------------------------
// 2) 字形 clamp：小行高不超 bounds，且不超过用户字号
// ---------------------------------------------------------------------------
const CONFIGURED = [20, 22, 24, 26];
let checked = 0;
for (let keyHeight = 20; keyHeight <= 80; keyHeight += 1) {
  for (const configured of CONFIGURED) {
    for (const symbol of [false, true]) {
      const requested = symbol ? configured + 2 : configured;
      const primary = geometry.glyphPrimarySize(configured, keyHeight, symbol);
      const secondary = geometry.glyphSecondarySize(keyHeight);
      const functionText = geometry.glyphFunctionSize(keyHeight);

      assert.ok(primary >= 12 - 1e-9, `主标签下限 12，h=${keyHeight}`);
      assert.ok(primary <= requested + 1e-9, `主标签不得超过用户字号(+2)，h=${keyHeight}`);
      // 行高*0.46 低于下限 12 时以 12 为准（PanelLayout 保底 12vp，极端矮行）；
      // 其余情况必须被行高压缩。
      if (keyHeight * 0.46 >= 12) {
        assert.ok(primary <= keyHeight * 0.46 + 1e-9, `主标签不得超过行高*0.46，h=${keyHeight}`);
      } else {
        assert.ok(primary === 12, `矮行以下限 12 为准，h=${keyHeight}`);
      }
      assert.ok(primary <= keyHeight + 1e-9, `主标签不得超键高，h=${keyHeight}`);

      assert.ok(
        secondary >= 8 - 1e-9 && secondary <= 10 + 1e-9,
        `提示字号须在 8..10，h=${keyHeight}`,
      );
      assert.ok(
        secondary <= Math.max(8, Math.min(10, keyHeight * 0.21)) + 1e-9,
        `提示上限 min(10, 行高*0.21)，h=${keyHeight}`,
      );

      assert.ok(
        functionText >= 11 - 1e-9 && functionText <= 25 + 1e-9,
        `功能文字 11..25，h=${keyHeight}`,
      );
      assert.ok(
        functionText <= Math.max(11, keyHeight * 0.48) + 1e-9,
        `功能文字按行高封顶，h=${keyHeight}`,
      );
      assert.ok(functionText <= keyHeight + 1e-9, `功能文字不得超键高，h=${keyHeight}`);

      // 竖向不重叠：主标签 + 右上提示必须仍落在键高内（最小真机行高由 PanelLayout 保底 12；
      // 20 起即为真实横屏/split 下界，测试覆盖 20..80）。
      assert.ok(primary + secondary <= keyHeight + 1e-9, `主标签+提示超过键高，h=${keyHeight}`);
      checked += 1;
    }
  }
}
assert.ok(checked >= 480, `应覆盖足量行高/字号组合，实际 ${checked}`);

// PanelLayout 的 keyHeight 下限是 12vp：极端矮行也必须保安全（12 字号，提示 8）。
for (let keyHeight = 12; keyHeight <= 19; keyHeight += 1) {
  assert.equal(
    geometry.glyphPrimarySize(20, keyHeight, false),
    12,
    `矮行主标签固定 12，h=${keyHeight}`,
  );
  assert.equal(geometry.glyphSecondarySize(keyHeight), 8, `矮行提示固定 8，h=${keyHeight}`);
  assert.ok(
    geometry.glyphFunctionSize(keyHeight) <= keyHeight + 1e-9,
    `矮行功能字不超键高，h=${keyHeight}`,
  );
}

// 用户把字号调到最大时，仍必须被行高压缩（不是固定 26/28 溢出）。
assert.ok(geometry.glyphPrimarySize(26, 36, false) < 26 - 1e-9, '特大字号在矮行高下必须收缩');
assert.ok(geometry.glyphPrimarySize(20, 80, false) === 20, '高行高下不应无故放大用户字号');

// ---------------------------------------------------------------------------
// 3) 头部 builder 结构：固定64 + 单份编码状态槽 + 主体44（不双加）
// ---------------------------------------------------------------------------
assert.ok(
  source.includes('.height(HEADER_HEIGHT).width(this.keyboardWidth)'),
  '头部容器必须用 HEADER_HEIGHT 常量',
);
assert.ok(
  source.includes('.height(HEADER_HINT_HEIGHT)'),
  'hint slot 必须用 HEADER_HINT_HEIGHT 常量',
);

// hint 只渲染一次，且始终占位（无内容时用空串），避免出现第二份 hint/status。
assert.equal((source.match(/this\.headerHint\(\)/g) || []).length, 1, 'headerHint() 只能渲染一次');
assert.ok(
  source.includes("Text(this.headerHintVisible() ? this.headerHint() : '')"),
  'hint slot 必须无条件占位',
);
assert.ok(!source.includes("}.height(14).width('100%')"), '不得保留旧的“条件渲染 14vp Row”写法');

// candidate/tool 主体统一使用44vp预算，不再硬编码旧内部高度。
/** 取某个 @Builder 或 private 方法的定义片段（支持带参 builder，如 clipboardAction）。 */
function builderBody(name) {
  const candidates = [`\n  ${name}(`, `\n  private ${name}(`]
    .map((signature) => source.indexOf(signature))
    .filter((index) => index >= 0);
  assert.ok(candidates.length > 0, `${name} 定义缺失`);
  const start = Math.min(...candidates);
  const stops = ['\n  @Builder', '\n  private ', '\n  build()']
    .map((signature) => source.indexOf(signature, start + 1))
    .filter((index) => index > start);
  const stop = stops.length > 0 ? Math.min(...stops) : source.length;
  return source.slice(start, stop);
}
for (const builder of [
  'candidateBar',
  'keyboardToolbar',
  'toolTabs',
  'shortcutEditorHeader',
  'pendingBar',
]) {
  const body = builderBody(builder);
  assert.ok(body.includes('.height(HEADER_BODY_HEIGHT)'), `${builder} 必须使用统一44vp主体预算`);
  assert.ok(!body.includes('.height(48)'), `${builder} 不得残留旧48vp内部高度`);
}

// 头部区域不得受候选展开影响；展开仍只替换 layoutWeight(1) 内容区。
const headerEnd = source.indexOf('.height(HEADER_HEIGHT).width(this.keyboardWidth)');
const headerStart = source.lastIndexOf('Column({ space: 0 }) {', headerEnd);
assert.ok(headerStart > 0 && headerEnd > headerStart, '头部 Column 结构缺失');
const headerRegion = source.slice(headerStart, headerEnd);
assert.ok(headerRegion.includes('headerHintVisible()'), '头部区域应包含固定 hint slot');
assert.ok(!headerRegion.includes('expanded'), '候选展开不得改变头部高度');
assert.ok(
  source.includes('}.width(this.keyboardWidth).layoutWeight(1)'),
  'child body 必须保持 layoutWeight(1)',
);
assert.ok(
  source.includes(
    'else if (this.expanded && this.candidates.length > 0) { this.expandedCandidates() }',
  ),
  '候选展开仍在 child body 分支内（不改总高）',
);

// ---------------------------------------------------------------------------
// 4) 字形 clamp 已接入真实 builder
// ---------------------------------------------------------------------------
for (const fn of ['glyphPrimarySize(', 'glyphSecondarySize(', 'glyphFunctionSize(']) {
  assert.ok(source.includes(fn), `${fn} 必须被真实 builder 使用`);
}
assert.ok(
  (source.match(/glyphFunctionSize\(/g) || []).length >= 3,
  'Shift/⌫/Enter 等功能文字应统一走 glyphFunctionSize',
);

assert.ok(
  source.includes('fontSize(glyphSecondarySize(this.keyHeight))'),
  '按键右上提示应使用 clamped 字号',
);
assert.ok(
  source.includes('glyphPrimarySize(this.keyFontSize, this.keyHeight, !letter)'),
  '字母/符号主标签应使用 clamped 字号',
);

// ---------------------------------------------------------------------------
// 5) 安全 UI 合同（Root 已集成；锁行为，不锁注释）：BASIC 只禁用联网/麦克风/
//    系统剪贴板/按键音入口，本地键盘与空格轻点保持可用。
// ---------------------------------------------------------------------------
for (const key of ['securityMode', 'fullAccess', 'securityStatus']) {
  assert.ok(
    source.includes(`@LocalStorageLink('${key}')`),
    `Panel 应读取 security storage: ${key}`,
  );
}

const keyboardSettings = builderBody('keyboardSettings');
assert.ok(
  (keyboardSettings.match(/\.enabled\(this\.fullAccess\)/g) || []).length >= 4,
  '设置/云候选/词库按钮必须在 BASIC 禁用',
);
assert.ok(keyboardSettings.includes('if (!this.fullAccess)'), '设置页应显示 BASIC 说明');
assert.ok(keyboardSettings.includes('inputSession.settings()'), '打开设置入口保留（仅 FULL 可点）');

const clipboardPanel = builderBody('clipboardPanel');
assert.ok(clipboardPanel.includes('if (!this.fullAccess)'), 'BASIC 剪贴板应显示不可用说明');
assert.ok(
  /}\s*else\s*{\s*PasteButton\(/.test(clipboardPanel),
  '系统 PasteButton 只能在 FULL 分支渲染',
);
assert.ok(
  clipboardPanel.includes('.enabled(this.fullAccess && this.connected && !this.pendingCommit)'),
  'BASIC 历史记录不可粘贴',
);
assert.ok(
  clipboardPanel.includes(
    "'复制记录', () => { inputSession.copyClipboardItem(item.id); }, false, this.fullAccess)",
  ),
  '复制记录按钮需传 available=fullAccess',
);

const clipboardAction = builderBody('clipboardAction');
assert.ok(
  clipboardAction.includes('available: boolean = true'),
  'clipboardAction 增加 available 参数',
);
assert.ok(clipboardAction.includes('.enabled(available)'), 'clipboardAction 必须真正 disabled');

const spaceKey = builderBody('spaceKey');
assert.ok(
  spaceKey.includes(
    "if (this.fullAccess && !this.password && this.voicePhase === 'idle') inputSession.startVoice(true)",
  ),
  '空格长按语音必须 FULL',
);
assert.ok(
  spaceKey.includes(
    "if (this.keyHold.tapAllowed(keyId) && this.voicePhase === 'idle') inputSession.space();",
  ),
  'BASIC 空格轻点必须仍可输入空格',
);
assert.ok(!/\.enabled\(this\.fullAccess/.test(spaceKey), '空格按钮本身不得因 BASIC 被 disabled');
assert.ok(
  spaceKey.includes("this.fullAccess && !this.password ? '空格，长按语音输入' : '空格'"),
  'BASIC 无障碍文案不得再提长按语音',
);

assert.ok(
  builderBody('keyboardToolbar').includes(
    'this.fullAccess && this.connected && this.editorVerified',
  ),
  '工具栏语音入口必须 FULL',
);
assert.ok(
  builderBody('inputTool').includes(
    "this.fullAccess && this.connected && this.editorVerified && !this.password && !this.pendingCommit && this.voicePhase === 'idle'",
  ),
  '输入方式-语音菜单必须 FULL',
);
assert.ok(
  builderBody('layoutTool').includes(
    "'悬浮语音', () => { this.floatingVoice(); }, this.fullAccess)",
  ),
  '悬浮语音菜单必须 FULL',
);
assert.ok(
  /menuTile\(\$r\('app\.media\.ime_sound'\), '按键音'.*this\.fullAccess/.test(source),
  '按键音设置必须 FULL',
);

// voiceCapsule：mic/写入 FULL；cancel/返键盘仍可用。
const voiceCapsule = builderBody('voiceCapsule');
assert.ok(
  voiceCapsule.includes('.focusable(false).enabled(this.fullAccess)'),
  'capsule 麦克风必须 FULL',
);
assert.ok(
  voiceCapsule.includes(".enabled(this.fullAccess && this.voicePhase === 'review')"),
  'capsule 写入必须 FULL',
);
assert.ok(voiceCapsule.includes("Button('键盘').focusable(false)"), 'capsule 返键盘必须保留');
const capsuleCancelStart = voiceCapsule.indexOf("Button('重新输入')");
const capsuleCancelEnd = voiceCapsule.indexOf('Button(', capsuleCancelStart + 1);
assert.ok(capsuleCancelStart >= 0 && capsuleCancelEnd > capsuleCancelStart, 'capsule 取消按钮缺失');
assert.ok(
  !voiceCapsule.slice(capsuleCancelStart, capsuleCancelEnd).includes('fullAccess'),
  'capsule 取消不能因 BASIC 被禁用',
);

const voicePanel = builderBody('voicePanel');
assert.ok(
  voicePanel.includes(".enabled(this.fullAccess && this.voicePhase === 'review')"),
  '非悬浮写入必须 FULL',
);
assert.ok(voicePanel.includes("Button('返回键盘')"), '返回键盘（取消）必须保留');
const stopStart = voicePanel.indexOf("Button('说完了')");
const stopEnd = voicePanel.indexOf('Button(', stopStart + 1);
assert.ok(stopStart >= 0 && stopEnd > stopStart, '“说完了”按钮缺失');
assert.ok(
  !voicePanel.slice(stopStart, stopEnd).includes('fullAccess'),
  '停止录音（资源释放）不得被 BASIC 门禁挡住',
);

// headerHint：preview/pinyin preedit 优先；status 正常时才显示 securityStatus，错误 status 不被覆盖。
const headerHintBody = builderBody('headerHint');
const previewIndex = headerHintBody.indexOf('this.previewSymbol');
const preeditIndex = headerHintBody.indexOf('if (this.preedit) return this.preedit;');
const securityIndex = headerHintBody.indexOf('return this.securityStatus;');
assert.ok(previewIndex > -1 && preeditIndex > previewIndex, 'preview 必须优先于 preedit');
assert.ok(securityIndex > preeditIndex, 'securityStatus 不得覆盖 pinyin preedit');
const securityBranch = headerHintBody.slice(preeditIndex, securityIndex);
for (const normalStatus of [
  "this.status === '可输入'",
  "this.status === 'Rime 拼音'",
  "this.status === '等待输入框'",
]) {
  assert.ok(
    securityBranch.includes(normalStatus),
    `securityStatus 只应在正常状态提示: ${normalStatus}`,
  );
}
assert.ok(
  builderBody('headerHintVisible').includes('!this.fullAccess'),
  'BASIC 必须让安全提示进入固定 header slot',
);

// 基础本地键盘不得因 BASIC 被 gray-out（仅网络/麦克风/系统剪贴板/声音入口受限）。
for (const builder of ['characterKey', 'keyRow', 'digitRow', 'bottomRow', 'numberPad']) {
  assert.ok(
    !builderBody(builder).includes('fullAccess'),
    `${builder} 不得因 BASIC 被 disabled（本地输入保持可用）`,
  );
}
assert.ok(
  builderBody('spaceKey').includes(
    '.enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady))',
  ),
  '空格按钮只受连接/提交状态限制，不因 BASIC 灰掉',
);

// Execute the real display methods: quiet idle, visible encoding, and fail-closed
// security/error status. These assertions do not claim to render ArkUI pixels.
function displayMethod(name) {
  const method = builderBody(name);
  return new Function(method.slice(method.indexOf('{') + 1, method.lastIndexOf('}')));
}
const hintVisible = displayMethod('headerHintVisible');
const hintText = displayMethod('headerHint');
const idle = {
  previewId: '',
  symbolFeedback: '',
  preedit: '',
  pendingCommit: false,
  fullAccess: true,
  connected: true,
  voicePhase: 'idle',
  utility: 0,
  layer: 0,
  rimeReady: true,
  chinese: true,
  status: '可输入',
  securityStatus: '基本安全模式',
};
assert.equal(hintVisible.call(idle), false, 'idle must not show a permanent tutorial');
assert.equal(hintText.call(idle), '');
assert.equal(hintVisible.call({ ...idle, preedit: 'ni hao' }), true);
assert.equal(hintText.call({ ...idle, preedit: 'ni hao' }), 'ni hao');
assert.equal(hintVisible.call({ ...idle, fullAccess: false }), true);
assert.equal(hintText.call({ ...idle, fullAccess: false }), '基本安全模式');
assert.equal(hintText.call({ ...idle, fullAccess: false, status: '写入失败' }), '写入失败');
assert.equal(hintText.call({ ...idle, fullAccess: false, preedit: 'ni' }), 'ni');
assert.ok(builderBody('keyboardToolbar').includes("Text(mode === 1 ? 'EN' : '拼')"));
assert.ok(builderBody('keyboardToolbar').includes('else this.inputMode(mode === 2)'));
assert.ok(builderBody('keyboardToolbar').includes('if (mode === 0) this.selectVoicePage()'));
const pageState = {
  invalidations: 0,
  utility: 0,
  expanded: true,
  invalidateKeyHold() {
    this.invalidations++;
  },
};
displayMethod('selectVoicePage').call(pageState);
assert.equal(pageState.utility, 9);
assert.equal(pageState.expanded, false);
assert.equal(pageState.invalidations, 1);
assert.ok(
  !builderBody('selectVoicePage').includes('inputSession.'),
  'navigation must not edit or start recording',
);
assert.ok(source.includes('else if (this.utility === 9) { this.voiceStartPanel() }'));
assert.ok(source.includes('else if (this.utility === 9) { this.keyboardToolbar() }'));
assert.ok(
  builderBody('voiceStartPanel').includes('.onClick(() => { this.voice(); })'),
  'recording requires a separate explicit action',
);
assert.ok(
  builderBody('toolPage').includes('this.toolbarShortcuts()'),
  'custom shortcuts remain reachable',
);
assert.ok(builderBody('toolbarShortcuts').includes('this.runShortcut(this.toolbarActions[slot])'));
assert.ok(
  builderBody('toolbarShortcuts').includes(
    'this.fullAccess && this.connected && this.editorVerified',
  ),
);

const preeditActionsEnabled = displayMethod('preeditActionsEnabled');
const composing = {
  ...idle,
  preedit: 'ni hao',
  password: false,
  pendingCommit: false,
  commitNeedsConfirmation: false,
  writeInFlight: false,
};
assert.equal(preeditActionsEnabled.call(composing), true);
assert.equal(
  preeditActionsEnabled.call({ ...composing, fullAccess: false }),
  true,
  'local preedit actions must stay available in BASIC',
);
for (const [key, value] of [
  ['connected', false],
  ['chinese', false],
  ['rimeReady', false],
  ['password', true],
  ['pendingCommit', true],
  ['commitNeedsConfirmation', true],
  ['writeInFlight', true],
  ['voicePhase', 'recording'],
  ['preedit', ''],
]) {
  assert.equal(preeditActionsEnabled.call({ ...composing, [key]: value }), false, key);
}
assert.ok(builderBody('candidateBar').includes('inputSession.clearPreedit(this.preedit)'));
assert.ok(builderBody('candidateBar').includes('inputSession.commitRawPreedit(this.preedit)'));
assert.ok(
  source.includes('(this.preedit.length > 0 || this.candidates.length > 0)'),
  'encoding actions remain reachable even when no candidate is available',
);

// Letter labels follow the actual row case, not an unconditional Chinese
// uppercasing transform. This is presentation only: InputSession still owns
// language/shift and normalizes Chinese input for Rime.
const rowMethod = builderBody('row');
const getRow = new Function(
  'index',
  rowMethod
    .slice(rowMethod.indexOf('{') + 1, rowMethod.lastIndexOf('}'))
    .replace(/: string\[\]/g, ''),
);
assert.equal(
  getRow
    .call({ layer: 0, keyboardLayout: 'standard', chinese: true, uppercase: false }, 0)
    .join(''),
  'qwertyuiop',
);
assert.equal(
  getRow
    .call({ layer: 0, keyboardLayout: 'standard', chinese: false, uppercase: false }, 0)
    .join(''),
  'qwertyuiop',
);
assert.equal(
  getRow
    .call({ layer: 0, keyboardLayout: 'standard', chinese: false, uppercase: true }, 0)
    .join(''),
  'QWERTYUIOP',
);
assert.equal(
  getRow.call({ layer: 0, keyboardLayout: 'split', chinese: true, uppercase: false }, 1).join(''),
  'asdfgghjkl',
);
assert.ok(
  builderBody('characterKey').includes('Text(letter ? key : localizedSymbol(key, this.chinese))'),
);
const bottom = builderBody('bottomRow');
assert.ok(bottom.includes("this.chinese ? '中' : 'EN'"));
assert.ok(bottom.includes("this.spaceKey(3.5, 'space:main')"));
assert.ok(bottom.includes("this.keyboardLayout === 'split' ? 1.25 : 1.8"));
assert.ok(
  bottom.includes("this.spaceKey(1.2, 'space:left')") &&
    bottom.includes("this.spaceKey(1.2, 'space:right')"),
  'split geometry stays unchanged',
);
assert.ok(bottom.includes('当前中文，点击切换英文，长按切换输入法'));
assert.ok(bottom.includes("this.bottomKey(this.layer > 0 ? 'ABC' : '123', 1.3"));
assert.ok(
  !bottom.includes("else { this.bottomKey('123'"),
  'standard row has one mode key, not a redundant seventh key',
);
assert.ok(
  builderBody('inputTool').includes("'符号键盘'"),
  'symbols stay explicitly reachable after bottom consolidation',
);
assert.ok(builderBody('inputTool').includes("'数字键盘'"));
assert.ok(builderBody('toolPage').includes('[0, 1, 2, 3, 4].slice(0, this.menuSplit(5))'));
assert.ok(builderBody('toolPage').includes('[0, 1, 2, 3, 4].slice(this.menuSplit(5))'));
assert.ok(
  builderBody('inputTool').includes('this.selectVoicePage()'),
  'voice menu navigates rather than silently starting recording',
);

assert.ok(builderBody('keyboardToolbar').includes("$r('app.media.openless_icon')"));
assert.ok(
  builderBody('keyboardToolbar').includes("Text('语音润色')"),
  'voice polish entry does not pretend to read the selected style',
);
assert.ok(
  builderBody('keyboardToolbar').includes('this.utility = 6'),
  'voice polish opens existing supported controls',
);
assert.ok(
  builderBody('keyboardToolbar').includes('OpenLess 工具与设置'),
  'brand keeps local tools reachable in BASIC',
);
assert.ok(
  !builderBody('keyboardToolbar').includes('inputSession.settings()'),
  'brand entry does not bypass BASIC startAbility restriction',
);

console.log('harmony-ime-header-layout: OK');
