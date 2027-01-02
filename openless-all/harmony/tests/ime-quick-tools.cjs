const assert = require('node:assert/strict');
const fs = require('node:fs');
const read = file => fs.readFileSync(`${__dirname}/../entry/src/main/ets/${file}.ets`, 'utf8');
const key = read('components/ime/ImeKey');
const menu = key.slice(key.indexOf('@Builder quickMenu()'), key.indexOf('private applyMode(id:'));
for (const name of ['翻译', '润色']) assert.ok(menu.includes(`this.onAssistant('${name}')`));
assert.ok(menu.includes("this.panel = '拍照输入'"));
assert.equal((menu.match(/MenuItem\(\)/g) || []).length, 4);
assert.doesNotMatch(menu, /更多工具|quickLabel\('emoji'/);
assert.equal(menu.split('session.openPhotoCapture(false, true)').length, 2);
for (const [glyph, title] of [["translation","快捷翻译"],["polish","文字润色"],["photo","拍照输入"],["voice","语音键盘"]]) {
  assert.ok(menu.includes(`this.quickLabel('${glyph}', '${title}')`));
}
assert.ok(key.includes('ImeToolIcon({ glyph: icon, iconSize: 21, foreground: ImeTheme.label })'));
assert.ok(menu.includes("this.quickLabel('voice', '语音键盘') }.onChange(() => { this.panel = '语音' })"));
assert.doesNotMatch(menu, /语音设置|quickLabel[(]'settings'|session[.]settings[(]/);
const session = read('inputmethod/InputSession');
const settings = session.slice(session.indexOf('  settings(voice:'), session.indexOf('无法打开设置', session.indexOf('  settings(voice:')));
assert.ok(settings.includes("voice ? 'settings-models' : 'settings-keyboard'"));
assert.ok(settings.includes("if (!this.requireFullAccess('应用设置')) return;"));
assert.ok(read('components/ime/ImeFunctionPanels').includes("this.panel === '语音') { ImeVoice("));
const voicePanel = read('components/ime/ImeVoicePanel');
for (const size of ['88', '44']) assert.ok(voicePanel.includes(`this.result() || this.phase === 'error' ? ${size} : this.micDiameter()`));
assert.ok(voicePanel.includes('ButtonType.Capsule : ButtonType.Circle'));
assert.ok(voicePanel.includes("Text(this.action()).fontSize('14vp').fontColor($r('app.color.ime_popup_accent_foreground')).maxLines(1)"));
assert.ok(voicePanel.includes("glyph: 'close', iconSize: 18, foreground: ImeTheme.label"));
const toolsPage = read('components/ime/ImeFunctionPanels');
const tile = toolsPage.slice(toolsPage.indexOf('@Builder tile(id:'), toolsPage.indexOf('private editAllowed('));
assert.ok(tile.includes('maxWidth: 76, maxHeight: 76'));
assert.ok(toolsPage.includes('constraintSize({ maxWidth: 520 })'));
assert.ok(tile.split('\n').map(s=>s.trim()).join('').includes("}.width('100%').height('100%').accessibilityText(imeToolLabel(id)).onClick(() => this.selectTool(id))"));
assert.ok(toolsPage.includes('width(index === this.toolIndicator ? 16 : 5)'));
assert.doesNotMatch(menu, /startVoice|insertText/);
const row = key.slice(key.indexOf('export struct ImeBottomRow'));
assert.ok(key.includes('bindMenu(this.quickMenu())') && key.includes("glyph: 'quickTools'"));
assert.ok(read('components/ime/ImeToolGlyphs').includes("id === 'quickTools'"));
const split = read('components/ime/ImeQwertyKeyboard').split('@Builder splitBottomRight()')[1].split('@Builder')[0];
for (const [section, guard] of [[row,'if (this.wide)'], [split,'if (this.wide())']]) {
  const at = section.indexOf('ImeQuickToolKey({');
  assert.ok(section.indexOf(guard) >= 0 && section.indexOf(guard) < at && at < section.indexOf("label: '123'"));
  assert.ok(section.slice(at, at + 160).includes('this.onAssistant(name)'));
}
const qwerty = read('components/ime/ImeQwertyKeyboard');
const compact = qwerty.match(/private compactTools[(][)]: boolean [{] return (.+) [}]/)[1];
for (const [layout, keyboardWidth, expected] of [['onehand',359,false],['onehand',360,true],['onehand',404,true],['floating',404,false],['standard',404,false]]) {
  assert.equal(require('node:vm').runInNewContext(compact,{layout,keyboardWidth}), expected);
}
assert.ok(qwerty.includes('wide: this.wide() || this.compactTools(), compactTools: this.compactTools()'));
const letters = qwerty.slice(qwerty.indexOf('@Builder letterGrid()'));
assert.ok(letters.includes('weight: this.commandWeight(false)') && letters.includes('weight: this.commandWeight(true)'));
assert.equal(letters.split("if (this.spacedCommands()) { Row() {}.width(this.wide() ? '1.1%' : 1) }").length-1,2);
const geometry = qwerty.slice(qwerty.indexOf('private wide()'),qwerty.indexOf('private applyMode('));
const caps = require('node:vm').runInNewContext(require('node:module').stripTypeScriptTypes(`class Caps { ${geometry} } new Caps()`),{ImeMetrics:{GAP:6}});
for (const [layout,w,left,right,gap] of [['onehand',320,1.5,1.5,6],['onehand',360,1.36,1.36,6],['onehand',404,1.36,1.36,6],['standard',600,1.36,1.36,8],['standard',360,1.5,1.85,6],['floating',319,1.5,1.5,5],['floating',320,1.36,1.36,5],['floating',360,1.36,1.36,5]]) {
  Object.assign(caps,{layout,keyboardWidth:w});
  assert.deepEqual([caps.commandWeight(false),caps.commandWeight(true),caps.gap()],[left,right,gap]);
}
assert.ok(read('components/ime/ImeQwertyKeyboard').includes('=> this.onAssistant(name)'));
assert.ok(read('pages/InputMethodPanel').includes("this.raisedPanel = this.raisedPanel === name ? '' : name"));
const modes = read('components/ime/ImeModeSwitcher');
assert.ok(modes.includes('currentKeyboardModeId(this.currentKeyboard) === id') && modes.includes('Polyline()'));
assert.equal(modes.split('this.selectionMark()').length - 1, 1);
const systemRow = modes.split('@Builder systemRow(')[1].split('@Builder formCell')[0];
assert.ok(modes.includes('=> !entry.current)') && !systemRow.includes('this.selectionMark()'));
assert.ok(systemRow.includes('.height(44)') && systemRow.includes('点击切换'));
const floatSize = key.match(/private modeFloatHeight[(][)]: number [{][^}]+[}]/)[0];
const popup = require('node:vm').runInNewContext(require('node:module').stripTypeScriptTypes(`class Popup { ${floatSize} } new Popup()`));
for (const [anchorTop, expected] of [[960,380],[320,304],[185,180]]) { popup.anchorTop=anchorTop; assert.equal(popup.modeFloatHeight(),expected); }
assert.ok(modes.includes('this.layout === id ? ImeTheme.candidatePrimary') && modes.includes('panelLayout.select(id)'));
assert.ok(modes.includes('ImeToolIcon({ glyph: id, iconSize: 24') && !modes.includes('Text(IME_FORM_LABELS[i])'));
const header = read('components/ime/ImeHeaderBar');
const brand = header.slice(header.indexOf('@Builder brand()'), header.indexOf('private toolbarSize()'));
assert.equal(brand.split('this.toolReducedMotion ? 0 : 200').length - 1, 2);
assert.equal(brand.split('.hitTestBehavior(HitTestMode.None)').length - 1, 2);
assert.ok(brand.includes(".opacity(this.panel === '工具' ? 1 : 0)") && brand.includes(".opacity(this.panel === '工具' ? 0 : 1)"));
assert.ok(header.includes('`${this.toolSection * 100}%`') && header.includes('this.toolReducedMotion ? 0 : 200'));
assert.ok(toolsPage.includes('.duration(this.toolReducedMotion ? 0 : 200)') && toolsPage.includes('.animation({ duration: this.toolReducedMotion ? 0 : 200'));
assert.ok(toolsPage.includes('this.indicateToolPage(target)'));
assert.ok(header.includes('glyph: id, iconSize: Math.min(this.toolbarSize(), ImeMetrics.TOOLBAR_ICON)'));
assert.ok(tile.includes('glyph: id, iconSize: ImeMetrics.TOOLBAR_ICON') && !tile.includes('foreground:'));
assert.ok(modes.indexOf('ForEach(IME_FORM_IDS') > modes.indexOf('.scrollable(ScrollDirection.Vertical)'));
assert.ok(modes.includes('Divider().strokeWidth(0.5).color(ImeTheme.separator).margin({ left: 16, right: 16'));
assert.equal(key.split(".shadow({ radius: 6, color: '#14000000', offsetX: 0, offsetY: 1 })").length - 1, 2);
const pad = read('components/ime/ImeInk').split('@Builder pad()')[1];
const removeInk = pad.split(".accessibilityText('删除')")[1].split('.onClick(() => {')[1].split('})')[0];
const effects = [];
const erase = require('node:vm').runInNewContext('(function(){' + removeInk + '})', {session:{backspace:()=>effects.push('delete')}});
for (const strokes of [[1], []]) erase.call({strokes,waitingInk:[], clear:()=>effects.push('clear')});
const waiting = [[1],[2]]; erase.call({strokes:[],waitingInk:waiting}); assert.deepEqual(waiting,[[1]]);
assert.deepEqual(effects,['clear','clear','delete']);
const panel = read('pages/InputMethodPanel');
const controls = panel.split('@Builder floatingControls()')[1].split('build()')[0];
const order = ["panelLayout.select('standard')", 'this.floatMoveTouch(e)', 'this.openFloatingVoice()'].map(s => controls.indexOf(s));
assert.ok(order[0] >= 0 && order[0] < order[1] && order[1] < order[2]);
assert.ok(controls.includes('padding({ left: 19, right: 19 })'));
assert.equal(controls.split('.width(24).height(24).borderRadius(12)').length-1,2);
assert.ok(controls.includes("glyph: 'floatRestore'") && controls.includes("glyph: 'standard', iconSize: 17") && !controls.includes('app.media.ime_standard') && controls.includes("glyph: 'voice'"));
assert.ok(panel.includes("this.leftHand ? 'handRight' : 'handLeft'") && panel.includes('session.setActorLeftHand(!this.leftHand)'));
const glyphs = read('components/ime/ImeToolGlyphs').replace('export function', 'function');
const renderer = read('components/ime/ImeToolIcon').split('@Component')[0].replace(/^import .*$/gm, '');
const draw = require('node:vm').runInNewContext(require('node:module').stripTypeScriptTypes([glyphs, renderer, '(id, px) => scaleGlyphCommands(imeToolGlyph(id), px)'].join('\n')));
const stroke = require('node:vm').runInNewContext(require('node:module').stripTypeScriptTypes(renderer + '\ntoolStrokeVp'));
assert.equal(stroke(24), 1.5); assert.equal(stroke(32), 1.8);
for (const size of [7,13,17,22,24,28,32,36]) {
  assert.ok(stroke(size) > 0 && stroke(size) + size * 0.86 < size);
}
for (const px of [14, 22, 49.5]) {
  const paths = ['resizeReset','resizeMove','resizeDone','close','handLeft','handRight','handEdit','handFull','quickTools','standard','split','floating','onehand','photo','translation','polish','computer','resize','clipboard','customize','kaomoji','拼音二十六键','拼音九键','手写','五笔键盘','笔画键盘'].map(id => draw(id, px));
  assert.equal(new Set(paths).size, 26);
  for (const p of paths) assert.ok(p.startsWith('M') && !/NaN|Infinity|undefined/.test(p));
}
assert.equal(toolsPage.slice(toolsPage.indexOf('@Builder toolPage(')).split(".columnsTemplate('1fr 1fr 1fr 1fr').rowsTemplate('1fr 1fr')").length - 1, 2);
assert.ok(toolsPage.includes('this.toolSwiper.showNext()') && toolsPage.includes('this.toolSwiper.showPrevious()'));
const gridMethods = toolsPage.slice(toolsPage.indexOf('private choiceSelected('), toolsPage.indexOf('@Builder choicePage('));
const choices = require('node:vm').runInNewContext(require('node:module').stripTypeScriptTypes('class Choices { '+gridMethods+' } new Choices()'), {currentKeyboardModeId: k=>k});
Object.assign(choices,{zh:false, keyboard:'手写',layout:'split'});
assert.equal(choices.choiceSelected('手写',false),false);
assert.equal(choices.choiceSelected('split',true),true);
choices.zh=true; assert.equal(choices.choiceSelected('手写',false),true);
assert.equal(draw('手写',22),draw('handwriting',22));
assert.ok(toolsPage.includes(".concat(['keyboardInk'])") && toolsPage.includes('session.toggleKeyboardInk()'));
{
  const input=read('inputmethod/InputSession');
  const methods=input.slice(input.indexOf('  cycleLetterGestureMode():'),input.indexOf('  actorSymbolLayout('));
  const store=new Map(); const imeStorage={get:k=>store.get(k),setOrCreate:(k,v)=>store.set(k,v)};
  const gestures=require('node:vm').runInNewContext(require('node:module').stripTypeScriptTypes('class G { '+methods+' } new G()'),{imeStorage});
  const config={}; let saved;
  Object.assign(gestures,{actorProConfig:()=>({...config}),saveActorPro:(c,cb)=>{saved=()=>{Object.assign(config,c);cb()};},writeSetting:(_,v,cb)=>cb()});
  gestures.toggleKeyboardInk(); assert.equal(store.size,0); saved();
  assert.equal(config.handwriting,true); assert.equal(store.get('letterGestureMode'),'OverlayHandwriting');
  gestures.toggleKeyboardInk(); assert.equal(store.get('letterGestureMode'),'NormalTap');
  gestures.cycleLetterGestureMode(); assert.equal(store.get('actorGlide'),true);
}
const pageMethods = toolsPage.slice(toolsPage.indexOf('private showToolPage('), toolsPage.indexOf('private runLayout('));
const pager = require('node:vm').runInNewContext(require('node:module').stripTypeScriptTypes([
  'class Pager {', pageMethods, '} new Pager()'
].join('\n')), { IME_MODES: ['拼音二十六键'], IME_FORM_IDS: ['standard'] });
const customOrder = Array.from({length:10}, (_,i) => 'tool'+(9-i));
let activeSection, commonCount;
Object.assign(pager, { toolPageIndex:0, tools:()=>customOrder,
  onToolPage:(section,count)=>{activeSection=section;commonCount=count;} });
assert.deepEqual(Array.from(pager.pages(), items => items.length), [8,2,1,1]);
assert.deepEqual(Array.from(pager.pages().slice(0,-2).flat()),customOrder);
const stepMethod = panel.slice(panel.indexOf('private stepMode('), panel.indexOf('private review('));
const host = require('node:vm').runInNewContext(require('node:module').stripTypeScriptTypes('class Host { '+stepMethod+' } new Host()'));
Object.assign(host, { panel:'工具', toolSwiper: {
  showNext:()=>pager.showToolPage(pager.toolPageIndex+1),
  showPrevious:()=>pager.showToolPage(pager.toolPageIndex-1)
} });
pager.showToolPage(0);
for (const [direction,page,section] of [[-1,0,0],[1,1,0],[1,2,1],[1,3,2],[1,3,2],[-1,2,1],[-1,1,0]]) {
  host.stepMode(direction);
  assert.equal(pager.toolPageIndex,page);
  assert.equal(activeSection,section);
  assert.equal(commonCount,2);
  assert.equal(host.panel,'工具');
}
for (const name of ['', '剪贴板', '候选', '符号']) {
  host.panel = name;
  const page = pager.toolPageIndex;
  host.stepMode(1);
  host.stepMode(-1);
  assert.equal(host.panel, name);
  assert.equal(pager.toolPageIndex, page);
}
// Exercise the actual header pan callback, including its dispatch boundary.
const panBody = header.split('.onActionEnd((event: GestureEvent) => {').at(-1).split('}))')[0];
const actions = [];
const pan = require('node:vm').runInNewContext('(function(event) {' + panBody + '})', {
  session: { hide: () => actions.push('hide') }
});
const swipe = (panel, offsetX, offsetY) => pan.call({ panel, onStep: dir => actions.push(dir) }, { offsetX, offsetY });
for (const name of ['', '剪贴板', '候选', '符号']) {
  swipe(name, 150, 2);
  swipe(name, -150, 2);
}
assert.deepEqual(actions, []);
swipe('工具', -150, 2);
swipe('工具', 150, 2);
swipe('', 2, 150);
assert.deepEqual(actions, [1, -1, 'hide']);
