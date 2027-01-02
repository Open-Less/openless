import { test } from 'node:test';
import assert from 'node:assert/strict';
import { SpeechPcm } from '../entry/src/main/ets/common/SpeechPcm.ts';

function take() {
  const frames = [], levels = [], stream = new SpeechPcm();
  const send = (data, level) => { frames.push(data); levels.push(level); };
  return { frames, levels, stream, send };
}
test('arbitrary capture boundaries preserve signed PCM and real RMS', () => {
  const { stream, frames, levels, send } = take();
  const pcm = new Int16Array(1280);
  pcm.fill(-4096,320,640); pcm.fill(32767,640,960); pcm.fill(-32768,960);
  for (let i=0;i<pcm.byteLength;i+=137) stream.push(pcm.buffer.slice(i,i+137),send);
  assert.deepEqual(levels,[0,0.5,1,1]);
  assert.deepEqual(Buffer.concat(frames),Buffer.from(pcm.buffer));
  assert.ok(frames.every(f=>f.length===640));
});
test('only intentional finish zero-pads the last whole samples once', () => {
  const {stream,frames,send}=take();
  const input=Uint8Array.of(1,2,3); stream.push(input.buffer,send); input.fill(9);
  stream.finish(send); stream.finish(send); stream.push(new ArrayBuffer(640),send);
  assert.equal(frames.length,1); assert.deepEqual([...frames[0].slice(0,3)],[1,2,0]);
  assert.ok(frames[0].slice(2).every(x=>x===0));
});
test('cancel discards tail and interrupts multi-frame capture immediately', () => {
  for (const bytes of [639,1920]) {
    const {stream,frames,send}=take();
    stream.push(new ArrayBuffer(bytes),(f,l)=>{send(f,l);stream.cancel()});
    stream.cancel();stream.finish(send);stream.push(new ArrayBuffer(640),send);
    assert.equal(frames.length,bytes===639?0:1);
  }
});
test('engine rejection closes take without replay', () => {
  const {stream,frames,send}=take();
  assert.throws(()=>stream.push(new ArrayBuffer(1280),()=>{throw Error('write')}),/write/);
  stream.push(new ArrayBuffer(640),send);stream.finish(send);assert.equal(frames.length,0);
});
test('maximum 60 seconds, never sends a surplus padded frame', () => {
  const {stream,frames,send}=take();stream.push(new ArrayBuffer(640*3001),send);
  stream.finish(send);assert.equal(frames.length,3000);
});
