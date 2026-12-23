// SPDX-License-Identifier: 0BSD
import test from 'node:test';
import assert from 'node:assert/strict';

globalThis.openWormsLocale = {text:key=>key, detail:String};
const {matchSound} = await import('./site/sound.js');

function player(read = async () => null) {
  const values = new Map([['openworms.replayVolume','62']]);
  globalThis.localStorage = {getItem:k=>values.get(k),setItem:(k,v)=>values.set(k,v)};
  const gain = {gain:{},connect(){}};
  globalThis.BaseAudioContext = class {
    get audioWorklet() { return {addModule:async()=>{}}; }
  };
  globalThis.AudioContext = class extends BaseAudioContext {
    async resume() { this.state='running'; }
    async close() { this.state='closed'; }
    createGain() { return gain; }
  };
  globalThis.AudioWorkletNode = class {
    port = {close(){},postMessage(){}};
    connect(target) { return target; }
    disconnect() {}
  };
  const button = {
    classList:{toggle(_,on){button.on=on;}},
    setAttribute(k,v){this[k]=v;},
  };
  const slider = {style:{setProperty(){}}};
  const viewer = {
    local:()=>true, sound_paths:()=>['effect.wav'],
    enable_sound(){this.starts++;}, starts:0,
    mute_sound(value){this.muted=value;}, disable_sound(){},
  };
  const sound = matchSound(button,slider,()=>viewer,async()=>read,()=>{},class {free(){}});
  return {button,slider,viewer,sound,gain,adjust(value){
    slider.valueAsNumber=value;
    return slider.oninput();
  }};
}

test('speaker, PLAY volume, zero and replay replacement agree', async () => {
  const {button,slider,viewer,sound,gain,adjust}=player();
  assert.equal(slider.value,'0');
  assert.equal(button.on,false);
  assert.equal(slider.disabled,false);
  await button.onclick();
  assert.equal(slider.value,'62');
  assert.equal(gain.gain.value,0.62);
  adjust(0);
  assert.equal(viewer.muted,true);
  assert.equal(button.on,false);
  adjust(37);
  assert.equal(viewer.muted,false);
  assert.equal(button.on,true);
  button.onclick();
  assert.equal(slider.value,'0');
  button.onclick();
  assert.equal(slider.value,'37');
  await sound.reload();
  assert.equal(viewer.starts,2);
  assert.equal(gain.gain.value,0.37);
});

test('slider starts sound, changes during loading do not restart it, cancel ignores stale reads', async () => {
  let release, started;
  const reading = new Promise(resolve=>{started=resolve;});
  const {button,slider,viewer,adjust}=player(()=>new Promise(resolve=>{
    release=resolve;
    started();
  }));
  const pending=adjust(55);
  await reading;
  adjust(26);
  assert.equal(button.disabled,false);
  assert.equal(button['aria-busy'],'true');
  button.onclick();
  release(null);
  await pending;
  assert.equal(button['aria-busy'],'false');
  assert.equal(slider.value,'0');
  assert.equal(viewer.starts,0);
});

test('failed file access leaves both controls usable for a retry', async () => {
  let fail=true;
  const {button,slider,adjust}=player(async()=>{
    if (fail) throw Error('permission');
  });
  await adjust(40);
  assert.equal(slider.value,'0');
  assert.equal(button.disabled,false);
  fail=false;
  await button.onclick();
  assert.equal(slider.value,'40');
  assert.equal(button.on,true);
});
