// SPDX-License-Identifier: 0BSD
const {text:t,detail} = globalThis.openWormsLocale;

import {SoundFiles} from './openworms_web.js';

// A gesture opens the device. Match data and WAVs stay on this machine.
export function matchSound(button, slider, current, resource, report) {
  const supported = typeof AudioContext === 'function' && typeof AudioWorkletNode === 'function'
    && typeof BaseAudioContext === 'function' && 'audioWorklet' in BaseAudioContext.prototype;
  button.disabled = !supported;
  let context, output, muted = false, serial = 0;
  let gain;
  const key = 'openworms.replayVolume';
  try { slider.value = localStorage.getItem(key) ?? '100'; } catch {}
  function level() {
    const value = slider.valueAsNumber;
    slider.style.setProperty('--level',value+'%');
    slider.title = t('web.audio_volume',{percent:value});
    slider.disabled = !!current()?.local();
    if (gain) gain.gain.value = slider.disabled ? 1 : value/100;
    button.classList.toggle('on',!!output && !muted && (slider.disabled || value>0));
  }
  function status(label) {
    button.title = t(label);
    button.setAttribute('aria-label',button.title);
    level();
  }
  slider.oninput = () => {
    level();
    try { localStorage.setItem(key, slider.value); } catch {}
  };
  function relabel() {
    status(!supported ? 'web.audio_unsupported' :
      output ? (muted ? 'web.unmute' : 'web.mute') : 'web.sound_enable');
  }
  relabel();
  let pendingFrames = 0, needsFlush = false;
  function reset() {
    if (needsFlush) output?.port.postMessage(null);
    needsFlush = false;
  }
  function stop() {
    serial++;
    current()?.disable_sound();
    output?.disconnect();
    output?.port.close();
    output = null;
    muted = false;
    pendingFrames = 0;
    needsFlush = false;
    context?.close().catch(()=>{});
    context = null;
    gain = null;
    relabel();
    button.disabled = !supported;
  }
  button.onclick = async () => {
    if (output) {
      const id = serial;
      button.disabled = true;
      muted = !muted;
      current()?.mute_sound(muted);
      reset();
      try {
        if (muted) await context.suspend(); else await context.resume();
        if (id === serial) relabel();
      } catch (error) {
        if (id === serial) { stop(); report(t('notice.sound_unavailable',{error:detail(error)})); }
      } finally {
        if (id === serial) button.disabled = false;
      }
      return;
    }
    const viewer = current();
    if (!viewer) return;
    const id = ++serial;
    let files;
    button.disabled = true;
    try {
      context = new AudioContext();
      await context.resume();
      if (id !== serial) return;
      await context.audioWorklet.addModule('./pcm-worklet.js');
      if (id !== serial) return;
      files = new SoundFiles();
      for (const path of viewer.sound_paths()) {
        const bytes = await resource(path);
        if (id !== serial) return;
        if (bytes) files.supply(path, bytes);
      }
      const node = new AudioWorkletNode(context, 'openworms-pcm', {
        numberOfInputs:0, numberOfOutputs:1, outputChannelCount:[2],
      });
      const bank = files;
      files = null; // wasm-bindgen moves ownership, including on failure.
      viewer.enable_sound(bank, context.sampleRate);
      node.port.onmessage = ({data: releasedFrames}) => {
        if (output === node) pendingFrames -= releasedFrames;
      };
      node.onprocessorerror = () => {
        if (output === node) { stop(); report(t('web.audio_stopped')); }
      };
      output = node;
      gain = context.createGain();
      output.connect(gain).connect(context.destination);
      relabel();
      report('');
    } catch (error) {
      if (id === serial) { stop(); report(t('notice.sound_unavailable',{error:detail(error)})); }
    } finally {
      files?.free();
      if (id === serial) button.disabled = false;
    }
  };
  return {
    stop, reset, level, relabel,
    visibility() {
      reset();
      if (!context || !output || muted) return;
      const active = context;
      (document.hidden ? active.suspend() : active.resume()).catch(error => {
        if (active === context) { stop(); report(t('notice.sound_unavailable',{error:detail(error)})); }
      });
    },
    play(viewer) {
      if (!output || muted || context.state !== 'running') return;
      const pcm = viewer.take_sound();
      const frames = pcm.length / 2;
      if (!frames) return;
      // Credit includes messages in transit. A stalled worklet cannot build up an old soundtrack.
      if (pendingFrames + frames > context.sampleRate / 4) { reset(); return; }
      pendingFrames += frames;
      needsFlush = true;
      output.port.postMessage(pcm, [pcm.buffer]);
    },
  };
}
