const {test}=require('node:test');
const assert=require('node:assert/strict');
const read=p=>require('node:fs').readFileSync(__dirname+'/../entry/src/main/ets/'+p+'.ets','utf8');
const page=read('pages/OverviewPage');
const reload=page.slice(page.indexOf('private async reload'),page.indexOf('private homeScroller'));
const script=require('node:module').stripTypeScriptTypes([read('data/OverviewSnapshot').replace(/^import .*$/m,'').replace('export class','class'), 'class Home { readGeneration=0; viewActive=true; '+reload+' } new Home()'].join('\n'));
test('activity only: delayed, failed and retired reads preserve the last valid totals',async()=>{
  const jobs=[]; const home=require('node:vm').runInNewContext(script,{Api:{activity(){const job=Promise.withResolvers();jobs.push(job);return job.promise}}});
  assert.doesNotMatch(page,/Api[.]history/);
  const old=home.reload(), latest=home.reload();
  jobs[1].resolve([{count:3,chars:200,durationMs:60000},{count:-1,chars:NaN}]);await latest;
  const snapshot=home.snapshot;assert.deepEqual([snapshot.count,snapshot.chars,snapshot.minutes],[3,200,4]);
  jobs[0].resolve([]);await old;assert.equal(home.snapshot,snapshot);
  const failed=home.reload();assert.equal(home.loading,false);jobs[2].reject(Error('offline'));await failed;
  assert.equal(home.error,'offline');assert.equal(home.snapshot,snapshot);
  const retired=home.reload();home.viewActive=false;jobs[3].resolve([]);await retired;assert.equal(home.snapshot,snapshot);
});
test('canvas survives startup and the menu blocks primary navigation',()=>{
  const root=read('pages/Index'),shell=read('components/AppShell');
  assert.equal(root.split('WindowCanvas()').length,2);assert.ok(root.indexOf('WindowCanvas()')<root.indexOf('AppShell({'));
  assert.doesNotMatch(shell,/radialGradient/);assert.match(shell,/HitTestMode.Block[\s\S]*this[.]floatingDock[(][)][\s\S]*DockMoreMenu/);
  assert.equal(read('components/ProductNavigation').split('.enabled(!this.moreOpen)').length,3);
});
