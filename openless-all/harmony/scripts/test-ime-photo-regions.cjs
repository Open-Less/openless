// node scripts/test-ime-photo-regions.cjs [path to TypeScript]
// Task cam53: normalized OCR regions + preview box mapping checks.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const ts = require(process.argv[2] || 'typescript');
const root = path.join(__dirname, '../entry/src/main/ets');
const source = name => fs.readFileSync(path.join(root, name + '.ets'), 'utf8');
function load(code, imports = {}) {
  const api = {};
  const js = ts.transpileModule(code, { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 } }).outputText;
  vm.runInNewContext(js, { exports: api, require: name => { if (!imports[name]) throw new Error('unexpected import ' + name); return imports[name]; }, setTimeout, clearTimeout });
  return api;
}
const noopKit = { camera: {}, cameraPicker: {} };
const ocr = load(source('inputmethod/ImePhotoOcr') + '\nexport { convertSystemResult };', {
  '@kit.CameraKit': noopKit,
  '@kit.CoreVisionKit': { textRecognition: {} },
  '@kit.ImageKit': { image: {} },
  '@kit.CoreFileKit': { fileIo: {} },
  '@kit.ArkTS': { util: {} }
});

// 1) pixel bounds normalize into 0..1 fractions of the OCR target size
const norm = ocr.normalizeOcrBlocks([
  { text: '你好', left: 100, top: 50, right: 700, bottom: 150 },
  { text: 'edge', left: -20, top: 0, right: 4000, bottom: 800 },
  { text: 'bad', left: NaN, top: 10, right: 200, bottom: 60 }
], 800, 400);
assert.deepEqual([norm[0].left, norm[0].top, norm[0].right, norm[0].bottom], [0.125, 0.125, 0.875, 0.375]);
assert.deepEqual([norm[1].left, norm[1].right], [0, 1], 'clamped into the frame');
assert.equal(norm[2].right, 0, 'invalid coordinates never create an edge target');
for (const key of ['left', 'top', 'right', 'bottom']) {
  for (const bad of [NaN, Infinity, -Infinity]) {
    const [row] = ocr.normalizeOcrBlocks([{text:'keep', left:10, top:20, right:80, bottom:90, [key]:bad}], 100, 100);
    assert.equal(row.text, 'keep');
    assert.equal(row.right, 0);
    assert.equal(row.bottom, 0);
  }
}
for (const invalid of [0, -1, NaN, Infinity]) {
  for (const [width, height] of [[invalid, 400], [800, invalid]]) {
    const input = [{text: 'keep', left: 10, top: 20, right: 300, bottom: 90}];
    const [row] = ocr.normalizeOcrBlocks(input, width, height);
    assert.equal(row.text, 'keep');
    assert.deepEqual([row.left, row.top, row.right, row.bottom], [0, 0, 0, 0]);
    assert.equal(input[0].right, 300);
  }
}

// Invalid coordinates must not enlarge a tap target toward the origin.
for (const blocks of [
  ocr.parseOcrBlocks(JSON.stringify([{text:'invalid', bounds:[null,10,200,60]}, {text:'valid', bounds:[20,80,200,120]}])),
  ocr.convertSystemResult({blocks:[{lines:[
    {value:'invalid', cornerPoints:[{x:NaN,y:10},{x:200,y:60}]},
    {value:'valid', cornerPoints:[{x:20,y:80},{x:200,y:120}]}
  ]}]}, 800, 400)
 ]) {
  const rows = ocr.normalizeOcrBlocks(blocks, 800, 400);
  assert.equal(rows.length, 2);
  assert.equal(rows.find(row => row.text === 'invalid').right, 0);
  assert.equal(rows.find(row => row.text === 'valid').right, 0.25);
}

// Large headings must not merge separate small rows or split a mixed-size baseline.
for (const layout of [
  [['标题',10,0,60],['副标题',10,70,130],['上',100,150,160],['下',0,164,174]],
  [['大',0,0,44],['小',80,4,16],['正文',0,60,72],['末行',0,83,95]]
]) {
  const expected = layout.map(([text]) => text);
  for (const first of layout) {
    const shuffled = [first,...layout.filter(row=>row!==first).reverse()];
    const blocks = shuffled.map(([text,left,top,bottom]) => ({text,left,top,right:left+30,bottom}));
    const sorted = ocr.orderedOcrBlocks(blocks);
    assert.deepEqual(Array.from(sorted,b=>b.text), expected);
    assert.equal(blocks[0].text,first[0]);
    assert.deepEqual(Array.from(ocr.orderedOcrBlocks(sorted),b=>b.text),expected);
  }
}

const mixed = ocr.parseOcrBlocks(JSON.stringify([
  { text: 'bottom', bounds: [10, 90, 90, 110] },
  { text: 'unknown', bounds: [null, 0, 200, 400] },
  { text: 'top', bounds: [100, 10, 190, 30] }
]));
assert.deepEqual(Array.from(mixed, row => row.text), ['top', 'unknown', 'bottom']);
const aligned = ocr.normalizeOcrBlocks(mixed, 800, 400);
assert.deepEqual(Array.from(aligned, row => row.right), [190 / 800, 0, 90 / 800]);

for (const bounds of [[10,0,10,20], [10,0,20,0], [30,0,20,20], [10,30,20,10], "oops"]) {
  const [row] = ocr.parseOcrBlocks(JSON.stringify([{text:'unknown', bounds}]));
  assert.equal(row.orderOnly, true);
}
for (const cornerPoints of [[{x:5,y:5}], [null,{x:5,y:5}], [{x:5,y:5},{x:5,y:20}]]) {
  const rows = ocr.convertSystemResult({blocks:[{lines:[
    {value:'bottom', cornerPoints:[{x:10,y:90},{x:90,y:110}]},
    {value:'unknown', cornerPoints},
    {value:'top', cornerPoints:[{x:100,y:10},{x:190,y:30}]}
  ]}]}, 800, 400);
  assert.deepEqual(Array.from(rows, row => row.text), ['top','unknown','bottom']);
  assert.equal(ocr.normalizeOcrBlocks(rows, 800, 400)[1].right, 0);
}
// 2) containRect: where an objectFit(Contain) image paints in the frame
for (const result of [{value:'A'}, {blocks:[{value:'B'}]}, {blocks:[{lines:[{value:'C'}]}]}]) {
  const rows = ocr.normalizeOcrBlocks(ocr.convertSystemResult(result, 800, 400), 800, 400);
  assert.equal(rows.length, 1);
  assert.ok(rows[0].text && rows[0].right === 0 && rows[0].bottom === 0);
}
const panelsSrc = source('components/ime/panels/PhotoInputPanel');
const { containRect, photoPreviewHeight, photoBox, photoHit, photoRegionKey } = load(
  panelsSrc.slice(panelsSrc.indexOf('export interface ContainRect'), panelsSrc.indexOf('/** photoPath is a sandbox filesystem path')));
const fit = containRect(300, 100, 800, 400); // scale = min(0.375, 0.25) = 0.25
assert.deepEqual([fit.width, fit.height, fit.x, fit.y], [200, 100, 50, 0]);
const square = containRect(120, 90, 100, 100);
assert.deepEqual([square.width, square.height, square.x, square.y], [90, 90, 15, 0]);
const zero = containRect(0, 90, 100, 100);
assert.deepEqual([zero.x, zero.y, zero.width, zero.height], [0, 0, 0, 0]);
const loose = containRect(120, 90, 0, 0);
assert.deepEqual([loose.x, loose.y, loose.width, loose.height], [0, 0, 120, 90], 'unknown bitmap fills the frame');

// 3) normalized region -> on-screen box through containRect
const frame = containRect(320, 160, 800, 400); // 320x160 at 0,0
const region = norm[0]; // 0.125,0.125..0.875,0.375
const box = photoBox(frame, region);
assert.deepEqual([box.x, box.y, box.width, box.height], [40, 20, 240, 40]);
for (const image of [[800,400],[400,800],[20,2000]]) {
  const f = containRect(300, 100, ...image);
  for (const p of [0, 0.495, 0.99]) {
    const b = photoBox(f, {left:p, right:p+0.01, top:p, bottom:p+0.01});
    assert.ok(b.x >= f.x && b.x+b.width <= f.x+f.width);
    assert.ok(b.y >= f.y && b.y+b.height <= f.y+f.height);
    if (p === 0.495) assert.deepEqual([b.x+b.width/2,b.y+b.height/2], [150,50]);
  }
}

// Enlarging tiny lines to 18vp must not give the last painted row every tap.
const nearby = [0.40, 0.46].map(top => ({left:0.2, right:0.7, top, bottom:top+0.02}));
for (const f of [containRect(300,100,800,400), containRect(120,80,400,800)]) {
  const x = f.x + 0.3*f.width, y = f.y + 0.41*f.height;
  const overlay = photoBox(f, nearby[1]);
  assert.ok(y >= overlay.y && y <= overlay.y + overlay.height);
  assert.equal(photoHit(f, nearby, 1, x, y), 0);
  assert.equal(photoHit(f, nearby, 0, x, f.y + 0.47*f.height), 1);
  assert.equal(photoHit(f, nearby, 1, NaN, y), -1);
  assert.equal(photoHit(f, nearby, 1, f.x - 1, y), -1);
  assert.equal(photoHit(f, [nearby[0], nearby[0]], 1, x, y), 1);
}
// A reused ArkUI row must not retain its previous position after resize.
const keyAt = (w, h, selected = false) => photoRegionKey(0, selected,
  photoBox(containRect(w, h, 400, 800), region));
const portraitKey = keyAt(320, 200);
assert.notEqual(portraitKey, keyAt(640, 100));
assert.notEqual(portraitKey, keyAt(400, 200), 'offset-only change');
assert.notEqual(portraitKey, keyAt(320, 200, true));
assert.equal(portraitKey, keyAt(320, 200));

// 4) preview height: result rows stay visible in short landscape panels
assert.equal(photoPreviewHeight(300, true, false), 80, 'result without regions keeps the old cap');
assert.equal(photoPreviewHeight(300, true, true), 80, 'roomy panel unchanged');
assert.equal(photoPreviewHeight(940,true,true),508);
assert.equal(photoPreviewHeight(600,true,true),324);
assert.equal(photoPreviewHeight(200, true, false), 0, 'cramped panel collapses without regions');
assert.equal(photoPreviewHeight(200, true, true), 100, 'regions keep a usable floor in landscape');
assert.equal(photoPreviewHeight(150, true, true), 0, 'no floor when the panel cannot afford one');
assert.equal(photoPreviewHeight(400, false, false), 150, 'viewfinder height untouched');
const photoSource = panelsSrc.split('export struct PhotoInputPanel {')[1];
const wideMethod = photoSource.split('  private widePhotoResult(')[1].split('  private needsPhotoRows(')[0];
const heightMethod = photoSource.split('  private previewHeight(')[1].split('  private regionRect(')[0];
const { ResultFrame } = load(`import { photoPreviewHeight } from 'geometry';
  export class ResultFrame { widePhotoResult(${wideMethod} previewHeight(${heightMethod} }`, { geometry: { photoPreviewHeight } });
const frameView = Object.assign(new ResultFrame(), {availableHeight:600, frameWidth:320, imageSize:[1600,900], hasResult:()=>true, hasRegions:()=>true});
assert.equal(frameView.previewHeight(), 180, 'landscape result uses natural aspect');
frameView.imageSize = [900,1600];
assert.equal(frameView.previewHeight(), 324, 'portrait result respects the panel budget');
const host = source('pages/InputMethodPanel');
const measure = host.split('PhotoInputPanel({ panel: $panel })')[1].split('.onAreaChange((_old: Area, area: Area) => {')[1].split('})')[0];
Object.assign(frameView,{availableWidth:780,availableHeight:600,photoPath:'synthetic'});
assert.equal(frameView.widePhotoResult(),true,'include the 1.30 aspect ratio boundary');
const hostView = {};
for (const [width,height,wide] of [[800,1280,false],[1280,800,true],[1024,768,true],[800,1280,false]]) {
  vm.runInNewContext(`{${measure}}`,Object.assign(hostView,{area:{width,height}}));
  assert.equal(hostView.widePhotoHost,wide);
  Object.assign(frameView,{availableWidth:Math.min(width*.94,wide?1120:720),availableHeight:Math.min(height*.92,940),photoPath:'synthetic'});
  assert.equal(frameView.widePhotoResult(),wide);
}
Object.assign(frameView,{availableWidth:780,availableHeight:210,frameWidth:372,photoPath:'synthetic',photoStatus:'识别到 3 段'});
assert.equal(frameView.widePhotoResult(),true);
assert.equal(frameView.previewHeight(),158,'wide pane reserves selection controls, not the right-hand buttons');
frameView.photoStatus='部分区域无法定位';
assert.equal(frameView.previewHeight(),116,'reserve two status lines');
frameView.hasRegions=()=>false;
assert.equal(frameView.previewHeight(),116,'text-only OCR keeps its photo alongside the rows');
for (const [availableWidth,availableHeight] of [[360,670],[540,200],[780,150],[779,600]]) {
  Object.assign(frameView,{availableWidth,availableHeight});
  assert.equal(frameView.widePhotoResult(),false);
}
assert.ok(photoSource.includes('!split && this.scrollPhotoOverview()') && photoSource.includes('!split && !this.scrollPhotoOverview()'));
// A valid OCR rectangle is not a usable target if the bitmap itself is too narrow.
const rowMethod = photoSource.split('  private needsPhotoRows(')[1].split('  private previewHeight(')[0];
const { RowView } = load(`import { containRect } from 'geometry';
  export class RowView { needsPhotoRows(${rowMethod} }`, { geometry: { containRect } });
const rowView = Object.assign(new RowView(), {photoPath:'fixture', hasRegions:()=>true,
  regions:[{left:0.1,right:0.8,top:0.1,bottom:0.2}], frameWidth:320, frameHeight:180,
  previewHeight:()=>180, imageSize:[1600,900]});
assert.equal(rowView.needsPhotoRows(), false);
for (const size of [[8000,200],[200,8000]]) {
  rowView.imageSize = size;
  assert.equal(rowView.needsPhotoRows(), true, 'thin photo keeps line selection: '+size);
}
rowView.imageSize=[900,1600];
assert.equal(rowView.needsPhotoRows(), false, 'regular portrait returns to box selection');
rowView.frameHeight=0; assert.equal(rowView.needsPhotoRows(), true);

// 5) sources wired: session publishes regions, panel draws tap boxes,
//    preview surface follows the laid-out container instead of a profile
const sessionSrc = source('inputmethod/InputSession');
assert.ok(sessionSrc.includes("setOrCreate('photoRegions', ocr.regions)"), 'session publishes regions');
assert.ok(sessionSrc.includes("setOrCreate('photoImageSize'"), 'session publishes image size');
assert.equal((sessionSrc.match(/setOrCreate\('photoRegions', \[\]\)/g) || []).length, 3, 'regions cleared on every photo reset');
const resizeBody = panelsSrc.split('.height(this.previewHeight())')[1].split('area: Area) => {')[1].split('\n        })')[0];
const cancelStart = panelsSrc.indexOf('  private cancelPhotoDrag(');
const cancelEnd = panelsSrc.indexOf('  private startPhotoDrag(', cancelStart);
assert.ok(cancelStart >= 0 && cancelEnd > cancelStart);
const { Preview } = load(`export class Preview { frameWidth = 0; frameHeight = 0;
  ${panelsSrc.slice(cancelStart, cancelEnd)}
  resize(area) { ${resizeBody} } }`);
const preview = new Preview();
preview.dragResult = 7;
preview.rubber = { x: 1, y: 1, width: 10, height: 20 };
preview.resize({ width: 320, height: 160 });
assert.equal(preview.dragResult, -1, 'resize invalidates a drag in the old coordinate space');
assert.equal(preview.rubber.width, 0);
assert.equal(preview.rubber.height, 0);
for (const [width, height] of [[320,160], [0,160], [160,0], [NaN,160], [160,Infinity], [160,320]]) {
  preview.resize({width, height});
  const rect = photoBox(containRect(preview.frameWidth, preview.frameHeight, 800, 400), region);
  const visible = Number.isFinite(width * height) && width * height > 0;
  assert.equal(rect.width > 0 && rect.height > 0, visible, `${width}x${height}`);
}
assert.ok(panelsSrc.includes("@LocalStorageProp('photoRegions') regions"), 'panel reads regions');
assert.ok(panelsSrc.includes('photoToggleBlock(index, resultId)'), 'boxes toggle the same selection as the text rows');
const controls = panelsSrc.split('\n').filter((line, i, lines) =>
  /this\.photoSelection\(/.test(line) && lines[i - 1].includes('.enabled(!this.busy)'));
assert.equal(controls.length, 2, 'select-all and text rows lock while writing');
const overlaySource = panelsSrc.split('private photoRegion(')[1].split('  build()')[0];
assert.ok(overlaySource.includes('.enabled(!this.busy)'));
const handler = overlaySource.split('.onClick((event: ClickEvent) => {')[1].split('      })')[0];
const {click} = load('export function click(event, rect, index, session, SourceType, containRect, photoHit, resultId, photoBox) {' + handler + '}');
const panel = {busy:false, resultId:7, regions:nearby, frameWidth:300, frameHeight:100, imageSize:[800,400]};
const upper = photoBox(fit, nearby[1]), toggled = [];
const tap = source => click.call(panel, {source, x:110-upper.x, y:41-upper.y}, upper, 1,
  {photoToggleBlock:i => toggled.push(i)}, {TouchScreen:1}, containRect, photoHit, 7, photoBox);
tap(1); tap(2); panel.busy = true; tap(1); tap(2);
assert.deepEqual(toggled, [0,1]);
panel.busy = false; panel.resultId = 8;
tap(1); tap(2);
panel.resultId = 7; panel.frameWidth = 320;
tap(1); tap(2);
assert.deepEqual(toggled, [0,1], 'old result or resized region must not toggle a new row');
const commitBody = panelsSrc.split('  private commitPhoto(')[1].split('  private selectedCount(')[0];
const bindCommit = load('export function bind(session) { return class Panel { commitPhoto(' + commitBody + ' }; }').bind;
for (const polish of [false, true]) {
  const submitted = [];
  const Panel = bindCommit({photoCommit: (_, current, close, id) => submitted.push(['raw', id]),
    photoPolishCommit: (current, close, id) => submitted.push(['polish', id])});
  const view = Object.assign(new Panel(), {appearance:1, resultId:4, panel:'拍照输入', busy:false});
  const old = view.commitPhoto(polish, 4);
  view.resultId = 5; old();
  const prior = view.commitPhoto(polish, 5);
  view.appearance++; prior();
  const fresh = view.commitPhoto(polish, 5);
  view.busy = true; fresh(); view.busy = false; fresh();
  assert.deepEqual(submitted, [[polish ? 'polish' : 'raw', 5]]);
}
const camSrc = source('components/ime/ImeCameraPreview');
const previewUi = camSrc.slice(camSrc.indexOf('  build() {'));
assert.match(previewUi, /Text\('拍照输入'\)[\s\S]*关闭相机[\s\S]*this.statusText[\s\S]*XComponent\(/, 'header and hint outside the live surface');
assert.match(previewUi, /Alignment.Bottom[\s\S]*width\(72\).height\(72\)[^\n]*bottom: 14/, 'shutter is anchored to the image');
assert.match(previewUi, /width\(this.previewWidth\(\)\).height\(this.previewHeight\(\)\)[\s\S]*borderRadius\(18\).clip\(true\)/, 'rounded frame fits the stream');
assert.ok(previewUi.includes('.enabled(this.previewReady && !this.capturing)'));
assert.ok(camSrc.includes('.onSizeChange('), 'preview tracks container size changes');
assert.ok(camSrc.includes('surfaceWidth: this.getUIContext().vp2px(width)'));
const fitMethods = camSrc.slice(camSrc.indexOf('  private fitPreview('), camSrc.indexOf('  }',camSrc.indexOf('  private previewHeight(')) + 3);
const { Fit } = load(`export class Fit { ${fitMethods} }`);
const cameraFit = new Fit();
for (const [ratio,angle,w,h,x,y] of [[16/9,90,900,1200,675,1200],[4/3,270,900,1400,900,1200],[4/3,0,1200,450,600,450],[16/9,180,800,600,800,450]]) {
  Object.assign(cameraFit,{streamRatio:ratio,frameW:w,frameH:h}); cameraFit.fitPreview(angle);
  assert.ok(Math.abs(cameraFit.previewWidth()-x)<1e-6 && Math.abs(cameraFit.previewHeight()-y)<1e-6);
}
const profileMethods = camSrc.slice(camSrc.indexOf('  private pickPreviewProfile('),camSrc.indexOf('  }',camSrc.indexOf('    return best;',camSrc.indexOf('  private pickPhotoProfile('))) + 3);
const { Profiles } = load(`const camera = { CameraFormat:{ CAMERA_FORMAT_YUV_420_SP:1 } }; export class Profiles { ${profileMethods} }`);
const picker = new Profiles();
const profile = (width,height,format=1) => ({size:{width,height},format});
const wide = profile(1920,1080), normal = profile(1600,1200), small = profile(640,360), hd = profile(1280,720);
picker.photoProfile = picker.pickPhotoProfile([normal,wide]);
assert.equal(picker.photoProfile,wide);
assert.equal(picker.pickPreviewProfile([normal,wide],1000,1200),wide,'use the capture aspect even in a tall panel');
for (const list of [[wide,small,hd],[small,hd,wide]]) {
  assert.equal(picker.pickPreviewProfile(list,1280,720),hd,'equal aspect uses the closest pixel budget');
}
picker.photoProfile=normal;
assert.equal(picker.pickPreviewProfile([wide,normal],2400,480),normal);
const fallback = profile(1024,768,2);
assert.equal(picker.pickPreviewProfile([profile(0,720),fallback],800,600),fallback);
assert.equal(picker.pickPreviewProfile([profile(NaN,720)],800,600),undefined);
async function checkStaleRecognition() {
  const session = source('inputmethod/InputSession');
  const start = session.indexOf('  private clearPhotoResult(');
  const recognize = session.indexOf('  private async recognizeCapture(', start);
  assert.ok(recognize > start);
  const end = session.indexOf('\n  }', recognize);
  assert.ok(start >= 0 && end > start);
  const selection = session.indexOf('  private photoBlockTexts(');
  const stop = session.indexOf('  hide(): void', selection);
  assert.ok(selection > end && stop > selection);
  const refresh = session.indexOf('  async refreshPhotoResult(');
  assert.ok(refresh >= 0 && refresh < start);
  const open = session.indexOf('  closeInlineCamera(');
  assert.ok(open >= 0 && open < refresh);
  const grants = session.slice(session.indexOf('  private restrictedGrant('), session.indexOf('  private requireFullAccess('));
  const method = grants + session.slice(open, end + 4) + session.slice(selection, stop);
  let fileOps = 0;
  const { Capture } = load(`
    import { togglePhotoHits, selectedPhotoText, fileIo, photoMarkerPath, photoStatusPath, imeStorage, imeGroupDir, photoErrorDetail, imeOcrReadiness, recognizePhotoFileDetailed } from 'mock';
    export class Capture { ${method} }
  `, { mock: {
    ...require('../entry/src/main/ets/inputmethod/photo/PhotoSelection.ts'),
    imeStorage: { get: key => state.get(key), setOrCreate(key, value) { writes.push(key); state.set(key, value); } },
    imeGroupDir: context => context.directory.promise, photoErrorDetail: error => error.message,
    photoMarkerPath: () => 'marker', photoStatusPath: () => 'status',
    fileIo: { OpenMode: {}, unlinkSync() { fileOps++; }, openSync() { fileOps++; return { fd: 1 }; }, closeSync() {} },
    imeOcrReadiness: async () => ({ ready, message: 'unavailable' }),
    recognizePhotoFileDetailed: path => pending.get(path).promise
  } });
  const state = new Map(), pending = new Map(), writes = [];
  let ready = true;
  for (const stale of [true, false]) {
    const launch = new Capture();
    const directory = Promise.withResolvers();
    Object.assign(launch, { context: { directory }, photoSequence: 0,
      requireFullAccess: () => true, closeInlineCamera: () => {} });
    const opening = launch.openPhotoCapture(true);
    assert.equal(state.get('photoBusy'), true);
    if (stale) {
      launch.photoSequence++;
      state.set('photoPhase', 'recognizing');
      state.set('photoStatus', 'new');
    }
    const count = writes.length;
    directory.reject(new Error('directory unavailable'));
    await opening;
    if (stale) assert.equal(writes.length, count);
    assert.equal(state.get('photoBusy'), stale);
    assert.equal(state.get('photoPhase'), stale ? 'recognizing' : 'blocked');
    assert.equal(state.get('photoStatus'), stale ? 'new' : '无法定位拍照共享目录：directory unavailable');
    state.clear();
  }
  for (const change of ["client", "access", "password", "verified", "closed", "none"]) {
    const launch = new Capture(), directory = Promise.withResolvers();
    let watches = 0, starts = 0, access = true;
    fileOps = 0;
    Object.assign(launch, { context: { directory, startAbility: async () => { starts++; launch.closeInlineCamera(); } },
      client: {}, photoSequence: 0, fullAccess: () => access, requireFullAccess: () => access,
      watchPhotoCapture: () => { watches++; } });
    state.set('editorVerified', true);
    const opening = launch.openPhotoCapture(true);
    if (change === 'client') launch.client = {};
    if (change === 'closed') launch.closeInlineCamera();
    if (change === 'access') access = false;
    if (change === 'password') state.set('password', true);
    if (change === 'verified') state.set('editorVerified', false);
    directory.resolve('synthetic');
    await opening;
    assert.equal(starts, change === 'none' ? 1 : 0, change);
    assert.equal(watches, starts, change);
    assert.equal(fileOps > 0, change === 'none', change);
    assert.equal(state.get('photoBusy'), false);
    state.clear();
  }
  // Closing A and opening B must leave B cancellable even after A settles.
  for (const failOld of [false, true]) for (const cancelNew of [false, true]) {
    const launch = new Capture(), first = Promise.withResolvers(), next = Promise.withResolvers();
    const starts = [], watches = [];
    fileOps = 0;
    Object.assign(launch, { photoSequence: 0, client: {}, fullAccess: () => true, requireFullAccess: () => true,
      context: { directory: first, startAbility: async request => { starts.push(request.parameters.photoDir); } },
      watchPhotoCapture: dir => watches.push(dir) });
    state.set('editorVerified', true);
    const old = launch.openPhotoCapture(true);
    launch.closeInlineCamera();
    launch.context.directory = next;
    const current = launch.openPhotoCapture(true);
    const count = writes.length;
    if (failOld) first.reject(new Error('old')); else first.resolve('old');
    await old;
    assert.equal(writes.length, count);
    assert.equal(fileOps, 0);
    assert.equal(state.get('photoBusy'), true);
    if (cancelNew) launch.closeInlineCamera();
    next.resolve('new');
    await current;
    assert.deepEqual(starts, cancelNew ? [] : ['new']);
    assert.deepEqual(watches, starts);
    assert.equal(fileOps > 0, !cancelNew);
    assert.equal(state.get('photoBusy'), false);
    assert.equal(state.get('photoPhase'), cancelNew ? 'idle' : 'capturing');
    state.clear();
  }
  const editor = new Capture();
  const inserted = [];
  Object.assign(editor, {
    photoBlocksData: [{ text: '甲' }, { text: '乙' }], photoSequence: 1, pendingEdits: 0, queue: Promise.resolve(),
    restrictedGrant: () => ({ client: { insertText: async text => { inserted.push(text); return false; } } }),
    reserveEdit() { this.pendingEdits++; return true; },
    grantValid: () => true, voiceAllowed: () => true, canWriteInk: () => true,
    localPolishText: text => text + '。'
  });
  state.set('photoPhase', 'result'); state.set('photoSelected', [0]);
  state.set('photoPolished', '新预览');
  const factory = panelsSrc.split('  private photoSelection(')[1].split('  @Builder')[0];
  const bind = load('export function bind(session) { return class Actions { photoSelection(' + factory + ' }; }').bind;
  const panelActions = new (bind(editor))();
  const staleRow = panelActions.photoSelection(0, 1), staleAll = panelActions.photoSelection(0);
  staleRow();
  assert.deepEqual(Array.from(state.get('photoSelected')), [0]);
  staleAll();
  assert.deepEqual(Array.from(state.get('photoSelected')), [0]);
  assert.equal(state.get('photoPolished'), '新预览');
  const toggleAll = panelActions.photoSelection(1);
  toggleAll();
  assert.deepEqual(Array.from(state.get('photoSelected')), [0, 1]);
  toggleAll();
  assert.deepEqual(Array.from(state.get('photoSelected')), []);
  panelActions.photoSelection(1, 0)();
  assert.deepEqual(Array.from(state.get('photoSelected')), [0]);
  state.set('photoPolished', '');
  for (const polish of [false, true]) {
    const before = writes.length;
    const close = () => assert.fail('stale action closed panel');
    if (polish) editor.photoPolishCommit(() => true, close, 0);
    else editor.photoCommit(false, () => true, close, 0);
    await editor.queue;
    assert.deepEqual(inserted, [], 'stale button must not submit a new photo');
    assert.equal(writes.length, before, 'stale button must not polish or update status');
  }
  editor.photoCommit(false, () => true, () => assert.fail('unexpected close'), 1);
  editor.photoToggleBlock(1, 1);
  assert.deepEqual(Array.from(state.get('photoSelected')), [0]);
  editor.photoSelectAll(1);
  editor.photoPolishCommit(() => true, () => assert.fail('unexpected close'), 1);
  assert.deepEqual(Array.from(state.get('photoSelected')), [0]);
  assert.equal(state.get('photoStatus'), '正在上屏…');
  await editor.queue;
  assert.deepEqual(inserted, ['甲']);
  assert.equal(state.get('photoBusy'), false);
  editor.photoToggleBlock(1, 1);
  assert.deepEqual(Array.from(state.get('photoSelected')), [0, 1]);
  editor.restrictedGrant = () => ({ client: { insertText: async text => { inserted.push(text); return true; } } });
  state.set('photoPath', 'synthetic'); state.set('photoBlocks', ['甲', '乙']);
  let closed = 0;
  editor.photoPolishCommit(() => true, () => closed++, 1);
  await editor.queue;
  assert.equal(closed, 1);
  assert.deepEqual(inserted, ['甲', '甲\n乙。']);
  assert.equal(state.get('photoPath'), '');
  assert.equal(state.get('photoPolished'), '');
  assert.equal(editor.photoBlocksData.length, 0);
  assert.equal(state.get('photoBlocks').length, 0);
  assert.equal(state.get('photoSelected').length, 0);
  assert.equal(editor.photoConsumed, true);
  Object.defineProperty(editor, 'context', { get() { assert.fail('consumed photo must not reopen'); } });
  await editor.refreshPhotoResult();
  state.clear();
  for (const available of [false, true]) {
    const capture = new Capture();
    pending.set('first', { promise: Promise.resolve({ blocks: [{ text: 'prior' }], regions: [{ slot: 0 }], width: 10, height: 20 }) });
    await capture.recognizeCapture('first', capture.photoSequence = 1, () => true);
    assert.equal(state.get('photoBlocks')[0], 'prior');
    state.set('photoPolished', 'prior');
    ready = available;
    const retake = Promise.withResolvers();
    pending.set('retake', retake);
    const next = capture.recognizeCapture('retake', capture.photoSequence = 2, () => true);
    if (available) retake.reject(new Error('offline'));
    await next;
    assert.equal(state.get('photoPhase'), 'blocked');
    assert.equal(state.get('photoBusy'), false);
    assert.equal(state.get('photoPath'), 'retake');
    assert.equal(state.get('photoPolished'), '');
    for (const key of ['photoSelected', 'photoImageSize', 'photoBlocks', 'photoRegions']) assert.equal(state.get(key).length, 0, key);
    assert.equal(capture.photoBlocksData.length, 0);
    ready = true;
  }
  for (const lateFailure of [false, true]) {
    const capture = new Capture();
    const old = Promise.withResolvers(), fresh = Promise.withResolvers();
    pending.set('old', old); pending.set('new', fresh);
    const first = capture.recognizeCapture('old', capture.photoSequence = 1, () => true);
    await new Promise(resolve => setImmediate(resolve));
    const second = capture.recognizeCapture('new', capture.photoSequence = 2, () => true);
    await new Promise(resolve => setImmediate(resolve));
    const result = { blocks: [{ text: 'new' }], regions: [{ slot: 0 }], width: 200, height: 300 };
    if (!lateFailure) { fresh.resolve(result); await second; }
    const count = writes.length;
    if (lateFailure) old.reject(new Error('stale'));
    else old.resolve({ ...result, blocks: [{ text: 'old' }] });
    await first;
    assert.equal(writes.length, count);
    assert.equal(state.get('photoBusy'), lateFailure);
    if (lateFailure) { fresh.resolve(result); await second; }
    assert.equal(state.get('photoPhase'), 'result');
    assert.equal(state.get('photoBusy'), false);
    assert.equal(state.get('photoPath'), 'new');
    assert.equal(state.get('photoBlocks')[0], 'new');
    assert.equal(state.get('photoResultId'), 2);
    assert.equal(state.get('photoRegions'), result.regions);
    assert.deepEqual(Array.from(state.get('photoSelected')), [0], 'fresh OCR selects all blocks');
    assert.equal(capture.photoSelectedText(), 'new');
    capture.photoSelectAll(2);
    assert.deepEqual(Array.from(state.get('photoSelected')), [], 'clear before checking stale drag');
    capture.photoAddBlocks([0], 1);
    assert.deepEqual(Array.from(state.get('photoSelected')), [], 'stale drag cannot select new text');
    capture.photoAddBlocks([0, 0, -1, 1], 2);
    assert.deepEqual(Array.from(state.get('photoSelected')), [0]);
    assert.equal(capture.photoBlocksData, result.blocks);
    state.set('photoPolished', 'previous');
    const switched = Promise.withResolvers();
    pending.set('switched', switched);
    let active = true;
    const third = capture.recognizeCapture('switched', capture.photoSequence = 3, () => active);
    await new Promise(resolve => setImmediate(resolve));
    active = false;
    if (lateFailure) switched.reject(new Error('lost focus'));
    else switched.resolve(result);
    await third;
    assert.equal(state.get('photoPhase'), 'idle');
    assert.equal(state.get('photoBusy'), false);
    assert.equal(state.get('photoPath'), '');
    assert.equal(state.get('photoPolished'), '');
    for (const key of ['photoSelected', 'photoImageSize', 'photoBlocks', 'photoRegions']) {
      assert.equal(state.get(key).length, 0, key);
    }
    assert.equal(capture.photoBlocksData.length, 0);
  }
}
// A populated block may contain only blank line placeholders. Keep it once, without a hit box.
const partial = ocr.convertSystemResult({value:'全文不应重复', blocks:[
  {value:'甲',lines:[{value:'甲',cornerPoints:[{x:10,y:10},{x:60,y:30}]}]},
  {value:'  中间一段  ',lines:[{value:' '},{value:''}]},
  {value:'乙',lines:[{value:' '},{value:'乙',cornerPoints:[{x:20,y:70},{x:60,y:90}]}]}
]},100,100);
assert.deepEqual(Array.from(partial,b=>b.text),['甲','中间一段','乙']);
const mapped = ocr.normalizeOcrBlocks(partial,100,100);
assert.deepEqual(Array.from(mapped,b=>b.right),[0.6,0,0.6]);
assert.equal(photoHit({x:0,y:0,width:100,height:100},mapped,1,50,50),-1);
checkStaleRecognition().then(() => console.log('test-ime-photo-regions: all assertions passed')).catch(error => {
  console.error(error); process.exitCode = 1;
});
