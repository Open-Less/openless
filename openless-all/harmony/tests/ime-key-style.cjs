// task-18 模式切换与按键样式：翻译/润色内切键盘不收起 Raised 卡；阴影/图标按小艺全键图收敛。
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const root = path.resolve(__dirname, '..');
const ime = path.join(root, 'entry/src/main/ets/components/ime');
const read = (p) => fs.readFileSync(path.join(root, p), 'utf8');
const key = fs.readFileSync(path.join(ime, 'ImeKey.ets'), 'utf8');
const bottomCaps = key.slice(key.indexOf('export struct ImeBottomRow'));
const wideCaps = Array.from(bottomCaps.matchAll(/weight: (?:this[.]wide [?] )?([0-9.]+)|[.]layoutWeight[(]([0-9.]+)[)]/g), m => Number(m[1] || m[2]));
assert.deepEqual(wideCaps, [1.9,1,1,1.1,1.82,1.1,1,1,1.9]);
const panel = read('entry/src/main/ets/pages/InputMethodPanel.ets');
// Raised 卡：panel='键盘' 是模式选择临时页，不得触发清卡。
assert.match(panel, /\!\['工具', '候选', '数字', '符号', '键盘'\]\.includes\(this\.panel\)/, "panelChanged 白名单含 '键盘'");
assert.match(panel, /this\.raisedPanel = ''/, '其它大页仍清 Raised 卡（对照）');
// 模式浮层 scrim：Down 关闭并 stopPropagation，Up/Cancel 只吞噬不放行到下方键。
assert.match(key, /if \(e\.type === TouchType\.Down\) args\.onClose\(\)/, 'overlay Down 关闭');
assert.match(key, /else if \(e\.type === TouchType\.Up \|\| e\.type === TouchType\.Cancel\) \{ e\.stopPropagation\(\); args\.onClose\(\) \}/, 'overlay Up/Cancel 吞噬并关闭（258: Up 不得落到下方键）');
assert.match(key, /e\.stopPropagation\(\)\s*if \(e\.type === TouchType\.Down\) \{ this\.closeFloat\(\) \}/, 'inline scrim 只在 Down 关闭');
// 浮层负尺寸防御：窗口宽度异常时不能给负宽。
assert.match(key, /if \(!Number\.isFinite\(avail\) \|\| avail <= 0\) return 244/, '浮层宽度负数防御');
assert.match(key, /Math\.max\(120, Math\.min\(244, avail\)\)/, '浮层宽度下限 120');
// 底行键盘键 tap 不得清 panel（浮层打开时 Up 冒泡会误触发）。
assert.match(key, /tap: \(\) => \{ this\.panel = this\.panel \}/, '键盘键 tap no-op');
assert.ok(!key.includes("tap: () => { this.panel = '' }"), '底行不得有清 panel 的 tap');
// 浅色实测参考：白色键帽，约两像素的下沿，按下不再画阴影。
const shadow = key.slice(key.indexOf('private capShadowOptions()'), key.indexOf('private capStroke()'));
assert.ok(shadow.includes('radius: this.numeric ? 0.8 : 0.35'));
assert.ok(shadow.includes('offsetY: this.numeric ? 0.3 : 0.9'));
assert.ok(shadow.includes('if (this.pressed || this.flat) return { radius: 0, color: Color.Transparent'));
const colors = JSON.parse(read('entry/src/main/resources/base/element/color.json')).color;
const swatch = name => colors.find(c => c.name === name).value;
assert.equal(swatch('ime_panel_background'), '#E3E4E6');
assert.equal(swatch('ime_key_background'), '#FFFFFF');
assert.equal(swatch('ime_function_background'), '#BCC1C7');
const alpha = parseInt(swatch('ime_key_shadow').slice(1, 3), 16) / 255;
assert.ok(alpha > 0.3 && alpha < 0.45, '下沿不应消失或变成黑色实线');
// 命令图标和底栏地球、空格槽。
assert.match(key, /return Math\.max\(18, Math\.min\(24, Math\.round\(21 \* scale\)\)\)/, 'commandSize 21');
assert.ok(key.includes('M13 2 A11 11') && key.includes('M13 2 A5 11'));
assert.ok(key.includes('M1 1 V6 H') && key.includes('this.micSlotWidth()'));
assert.ok(key.includes('M5.5 3 Q5.5 0.5') && key.includes('.fill(this.secondaryInk())'));
assert.ok(key.includes('.offset({ x: this.isCjkPunctuation() ? 1.5 : 0 })'));
assert.ok(key.includes('Text(this.actionLabel)'));
const { stripTypeScriptTypes } = require('node:module');
const slotSource = key.slice(key.indexOf('private micSlotWidth()'),key.indexOf('\n  }',key.indexOf('private micSlotWidth()'))+4);
const slotCap = require('node:vm').runInNewContext(stripTypeScriptTypes(`class Space { ${slotSource} } new Space()`));
for (const [spaceLayout,splitSpace,numeric,symbolSpace,ratio] of [['floating',false,false,false,.45],['onehand',false,false,false,.74],['standard',false,false,false,.55],['split',true,false,false,.85],['floating',false,true,false,.35],['floating',false,true,true,.143]]) {
  Object.assign(slotCap,{spaceLayout,splitSpace,numeric,symbolSpace,keyWidth:80});
  assert.equal(slotCap.micSlotWidth(),spaceLayout === 'standard' ? 42 : 80*ratio);
}
assert.ok(bottomCaps.includes('spaceLayout: this.bottomLayout'));
Object.assign(slotCap,{spaceLayout:'standard',splitSpace:false,numeric:false,symbolSpace:false,keyWidth:154});
assert.equal(slotCap.micSlotWidth(),42);
const swipe = require('node:vm').runInNewContext(stripTypeScriptTypes(key.match(/function punctuationSwipe[^}]+}/)[0]) + '; punctuationSwipe');
assert.equal(swipe(0, 26, 26), true);
assert.equal(swipe(0, 25, 26), false);
assert.equal(swipe(-25, 26, 26), false);
assert.equal(swipe(0, 40, 0), false);
assert.equal(swipe(0, -30, 26), false);
// 空格横杠：82x26 盒、最宽 88、笔画 1.9。
assert.match(key, /SPACE_PATH_BOX_W: number = 82/, '空格盒 82');
assert.match(key, /Math\.min\(88, this\.keyWidth \* 0\.84\)/, '空格最宽 88');
assert.match(key, /strokeWidth\(1\.9 \* this\.spaceTroughScale\(\)\)/, '空格笔画 1.9');
// 258 真因：浮层打开期间下方键不得 dispatch；Up 不得清 guard。
assert.match(key, /imeStorage\.setOrCreate\('modeFloatOpen', true\)/, 'openMode 置跨键浮层标记');
assert.match(key, /imeStorage\.get<boolean>\('modeFloatOpen'\) === true/, 'touch/finish 读跨键标记');
assert.ok(!key.includes('this.ignoreGesture = false\n        this.modeGuardUntil = 0'), 'Up 不得清 modeGuardUntil');
assert.match(key, /if \(this\.modeTap && \(this\.modeOpen \|\| imeStorage\.get<boolean>\('modeFloatOpen'\) === true/, 'finish 浮层期间不 dispatch');
// 浮层卡片阴影极淡。
assert.match(key, /radius: 6, color: '#14000000', offsetX: 0, offsetY: 1/, '浮层卡淡阴影');
// Ordinary and split layouts must send the same F/M alternatives.
const keyboard = fs.readFileSync(path.join(ime, 'ImeQwertyKeyboard.ets'), 'utf8');
assert.ok(keyboard.includes("this.letters('asdfg', '~@#$%', 'L')"));
assert.ok(keyboard.includes("this.letters('vbnm', '_:;?', 'R')"));
assert.ok(keyboard.includes("this.letters('asdfghjkl', '~@#$%&*()', '')"));
assert.ok(keyboard.includes("this.letters('zxcvbnm', \"'/-_:;?\", '')"));
assert.ok(keyboard.includes('hint: tips[i]'));
assert.ok(key.includes('session.insertSymbol(this.hint)'));
assert.ok(key.includes('items.push(this.hint)'));
const previewMethods = key.slice(key.indexOf('private popupSize()'), key.indexOf('private isCjkPunctuation()'));
const previewKey = require('node:vm').runInNewContext(stripTypeScriptTypes(`class Preview { ${previewMethods} } new Preview()`));
Object.assign(previewKey, {alternate:'g', keyWidth:32, anchorWidth:32, anchorTop:140, windowSize:()=>[390,800]});
assert.equal(previewKey.popupSize(),'30vp');
assert.equal(previewKey.popupWidth(),48);
assert.equal(previewKey.popupRise(),62);
for (const x of [16,195,374]) {
  previewKey.anchorLeft=x-16;
  const left=x+previewKey.popupShiftX();
  assert.ok(left>=4 && left+previewKey.popupWidth()<=386);
  if(x===195) assert.equal(left+24,x);
}
previewKey.anchorTop=42;
assert.equal(previewKey.popupRise(),38);
Object.assign(previewKey,{alternate:'',previewLetter:'j',anchorTop:120,anchorLeft:0});
assert.equal(previewKey.popupWidth(),62); assert.equal(previewKey.popupRise(),57);
assert.equal(previewKey.popupSize(),'34vp'); assert.equal(16+previewKey.popupShiftX(),4);
assert.ok(key.includes('this.alternate || this.previewLetter || this.label'));
assert.ok(key.includes(".fontColor(this.alternate || this.previewLetter ? $r('app.color.ime_choice_highlight') : this.ink())"));
assert.ok(key.includes(".height(this.alternate ? 60 : (this.previewLetter ? 53 : 32))"));
assert.ok(key.includes(".backgroundColor(i === this.choiceSelect ? $r('app.color.ime_choice_highlight') : Color.Transparent)"));
const choiceCode = key.slice(key.indexOf('private choiceAlternatives()'), key.indexOf('private windowSize()'));
const menuKey = require('node:vm').runInNewContext(stripTypeScriptTypes(`class Key { ${choiceCode} } new Key()`));
const commits = [];
Object.assign(menuKey, {anchorTop:120, anchorHeight:54, windowSize:()=>[360,640], onChoice:v=>commits.push(v)});
for (const [code, hint, hideHint, x, expected] of [['g','%',false,180,'G%g'],['q','1',true,18,'Qq'],['p','0',true,342,'Pp'],['q','1',false,18,'Q1q']]) {
  Object.assign(menuKey, {code, hint, hideHint});
  menuKey.trackChoice('open',x,144);
  assert.equal(menuKey.choiceItems.join(''), expected);
  const left = menuKey.choiceLeftWindow(), w = menuKey.choiceCellWidth();
  assert.ok(left >= 8 && left + w * expected.length <= 352);
  for (let i=0;i<expected.length;i++) assert.equal(menuKey.choiceSelection(left + (i+0.5)*w,90),i);
  menuKey.trackChoice('move',x,144); assert.equal(menuKey.consumeChoice(), true);
  assert.equal(menuKey.consumeChoice(), false);
  menuKey.trackChoice('open',x,144); menuKey.trackChoice('move',-1,90); menuKey.consumeChoice();
  menuKey.trackChoice('open',x,144); menuKey.trackChoice('cancel',x,144); menuKey.consumeChoice();
}
assert.deepEqual(commits,['%','Q','P','1']);
// Narrow windows and a top row close to the panel edge share paint/hit geometry.
for (const width of [168, 240, 360, 1138]) {
  for (const x of [12, width - 12]) {
    Object.assign(menuKey,{code:'q',hint:'1',hideHint:false,anchorTop:42,anchorLeft:x-10,anchorWidth:20,windowSize:()=>[width,240]});
    menuKey.trackChoice('open',x,64);
    const left=menuKey.choiceLeftWindow(), cell=menuKey.choiceCellWidth(), top=menuKey.anchorTop-menuKey.choiceRise();
    assert.ok(top >= 4 && left >= 8 && left + 3*cell <= width - 8 + 1e-6);
    assert.equal(cell,Math.min(38,(width-16)/3));
    assert.equal(menuKey.choiceShiftX()+x,left);
    for(let n=0;n<3;n++) assert.equal(menuKey.choiceSelection(left+(n+0.5)*cell,top+27),n);
    assert.equal(menuKey.choiceSelection(left-1,top+27),-1);
    menuKey.trackChoice('cancel',x,64);
  }
}
const keyMethod = name => {
  const start = key.indexOf('  private ' + name + '(');
  assert.ok(start >= 0, name);
  return key.slice(start, key.indexOf('\n  }', start) + 4);
};
const TouchType = {Down:0, Move:1, Up:2, Cancel:3};
let binding = 1; const sent = [];
const punct = require('node:vm').runInNewContext(stripTypeScriptTypes(`class Cap { ${['touch','finish','tapKey','disarmHold','voiceRouteCurrent'].map(keyMethod).join('\n')} } new Cap()`), {
  TouchType, activeHoldCancels:new Set(), clearTimeout:()=>{}, punctuationSwipe:swipe, imeStorage:{get:()=>false},
  session:{bindingVersion:()=>binding, insertSymbol: v=>sent.push(v)}
});
Object.assign(punct,{label:'，',hint:'！',punctuation:true,swipe:true,swipeDistance:26,deleteSteps:-1,deleteToken:-1,holdEpoch:0,tap:()=>sent.push(punct.label)});
function fire(type, y=100, id=1, count=1) {
  punct.touch({type, touches:Array(type===2 ? 0 : count), changedTouches:[{id,windowX:50,windowY:y}], stopPropagation(){}});
}
fire(0); fire(2); fire(2);
fire(0); fire(1,60); assert.equal(punct.alternate,'！'); fire(2,60); fire(2,60);
fire(0); fire(1,60); fire(2,100);
fire(0); fire(3); fire(2,60);
fire(0); fire(1,60,1,2); fire(2,60);
fire(0); binding++; fire(2,60);
fire(0); fire(2,NaN); fire(0); fire(2,60,7);
punct.swipe=false; fire(0); fire(2,60);
punct.swipe=true; punct.label='.'; punct.hint='?'; fire(0); fire(2,74);
assert.deepEqual(sent,['，','！','，','，','?']);
punct.onAlternateMark = mark => sent.push('pad:' + mark);
fire(0); fire(2,70); assert.equal(sent.at(-1),'pad:?');
assert.equal(key.split('onAlternateMark: (mark: string) => this.onMark(mark)').length - 1, 2);
const sessionSource = read('entry/src/main/ets/inputmethod/InputSession.ets');
const setup = sessionSource.slice(sessionSource.indexOf('const numbers = new Map<string, number>([['), sessionSource.indexOf('const flags = new Map<string, boolean>();', sessionSource.indexOf('let voiceHoldDelay = 250;')));
const loadDelay = require('node:vm').runInNewContext(stripTypeScriptTypes(`async settings => { ${setup} return [numbers.get('holdDelay'), voiceHoldDelay]; }`));
(async () => {
  for (const stored of [undefined, 250, 350, 500, 650, 800]) {
    const [delay, voiceDelay] = await loadDelay({get:(k,d)=>k==='holdDelay' ? stored ?? d : d});
    assert.equal(delay, stored ?? 350);
    let armed;
    Object.assign(punct,{label:'空格',hold:'voice',punctuation:false,delay,voiceDelay,armHold:ms=>{armed=ms}});
    fire(0); assert.equal(armed, stored ?? 250); fire(3);
  }
  console.log('ime-key-style: OK');
})().catch(e=>{console.error(e);process.exitCode=1});
