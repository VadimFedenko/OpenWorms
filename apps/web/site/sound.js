// SPDX-License-Identifier: 0BSD
const {text:t,detail} = globalThis.openWormsLocale;

// A gesture opens the device. Match data and WAVs stay on this machine.
export function matchSound(button, slider, current, audioReader, report, SoundFiles) {
  const supported = typeof AudioContext === 'function' && typeof AudioWorkletNode === 'function'
    && typeof BaseAudioContext === 'function' && 'audioWorklet' in BaseAudioContext.prototype;
  const key = 'openworms.replayVolume';
  const muteKey = 'openworms.muted';
  let muted = false;
  let last = 30, volume = 0, serial = 0;
  let context, output, gain, loading = false;
  let pendingFrames = 0, needsFlush = false;
  try {
    muted = localStorage.getItem(muteKey) === 'true';
    const saved = Number(localStorage.getItem(key));
    if (Number.isInteger(saved) && saved > 0 && saved <= 100) last = saved;
  } catch {}

  const audible = () => !!output && volume > 0 && context.state === 'running';
  function level() {
    const playing = audible();
    const value = loading || playing ? volume : 0;
    slider.value = String(value);
    slider.style.setProperty('--level',value+'%');
    slider.title = t('web.audio_volume',{percent:value});
    button.disabled = slider.disabled = !supported || !current();
    button.classList.toggle('on',playing);
    button.setAttribute('aria-busy',String(loading));
    button.title = t(!supported ? 'web.audio_unsupported' : loading ? 'web.audio_loading' :
      playing ? 'web.mute' : output ? 'web.unmute' : 'web.sound_enable');
    button.setAttribute('aria-label',button.title);
    if (gain) gain.gain.value = value/100;
  }
  function reset() {
    if (needsFlush) output?.port.postMessage(null);
    needsFlush = false;
  }
  function disconnect() {
    serial++;
    loading = false;
    output?.disconnect();
    output?.port.close();
    output = gain = null;
    pendingFrames = 0;
    needsFlush = false;
  }
  function stop() {
    disconnect();
    current()?.disable_sound();
    volume = 0;
    context?.close().catch(()=>{});
    context = null;
    level();
  }
  function fail(error) {
    stop();
    report(t('notice.sound_unavailable',{error:detail(error)}));
  }
  function resume(active) {
    // A browser can defer resume indefinitely. Keep the controls usable meanwhile.
    active.resume().catch(error => { if (context === active) fail(error); });
  }
  async function start() {
    const viewer = current();
    if (!viewer || loading) return;
    const id = ++serial;
    const valid = () => id === serial && viewer === current();
    loading = true;
    level();
    let files;
    try {
      if (!context) {
        const active = context = new AudioContext();
        active.onstatechange = () => { if (active === context) level(); };
        resume(active);
        await active.audioWorklet.addModule('./pcm-worklet.js');
        if (!valid()) return;
      }
      const read = await audioReader(valid);
      if (!valid()) return;
      if (!read) { stop(); return; }
      files = new SoundFiles();
      for (const path of viewer.sound_paths()) {
        const bytes = await read(path);
        if (!valid()) return;
        if (bytes) files.supply(path, bytes);
      }
      const bank = files;
      files = null; // wasm-bindgen moves ownership, including on failure.
      viewer.enable_sound(bank, context.sampleRate);
      const node = output = new AudioWorkletNode(context, 'openworms-pcm', {
        numberOfInputs:0, numberOfOutputs:1, outputChannelCount:[2],
      });
      node.port.onmessage = ({data: releasedFrames}) => {
        if (output === node) pendingFrames -= releasedFrames;
      };
      node.onprocessorerror = () => {
        if (output === node) { stop(); report(t('web.audio_stopped')); }
      };
      gain = context.createGain();
      output.connect(gain).connect(context.destination);
      loading = false;
      level();
      report('');
    } catch (error) {
      if (valid()) fail(error);
    } finally {
      files?.free();
    }
  }
  function setVolume(value) {
    if (!supported || !current()) return;
    if (muted !== !value) {
      muted = !value;
      try { localStorage.setItem(muteKey,String(muted)); } catch {}
    }
    if (value) {
      last = value;
      try { localStorage.setItem(key,String(last)); } catch {}
    }
    const wasMuted = !volume;
    volume = value;
    if (loading && !value) { stop(); return; }
    if (output) {
      if (wasMuted !== (value === 0)) {
        current().mute_sound(!value);
        reset();
      }
      if (value && context.state !== 'running') resume(context);
    } else if (value && !loading) {
      return start();
    }
    level();
  }
  button.onclick = () => setVolume(loading || audible() ? 0 : last);
  slider.oninput = () => setVolume(slider.valueAsNumber);
  level();
  return {
    stop, reset, level, relabel:level,
    folderReady() {
      if (!muted && !loading && !output) return setVolume(last);
    },
    unlock() {
      if (volume && context?.state === 'suspended') resume(context);
    },
    reload() {
      if (loading) {
        const requested = volume;
        stop();
        return setVolume(requested);
      }
      disconnect();
      if (volume) return start();
      level();
    },
    visibility() {
      reset();
      const active = context;
      if (!active) return;
      if (!document.hidden) resume(active);
      else active.suspend().catch(error => { if (context === active) fail(error); });
    },
    play(viewer) {
      if (!output || !volume || context.state !== 'running') return;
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
