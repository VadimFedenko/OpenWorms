const {text:t, detail, preferences} = globalThis.openWormsLocale;

import {time, timeline} from './timeline.js';
import {controls} from './controls.js';
import {matchSound} from './sound.js';
import {library, localData} from './library.js';
import {connect} from './gpu.js';
import {displaySettings} from './display.js';
import init, {SoundFiles, canvas_shader, GraphicsSource, PendingReplay, set_viewer_language} from './openworms_web.js';

const byId = id => document.getElementById(id);
const canvas = document.querySelector('canvas');
const bar = timeline(byId('seek'), at => command(v => { if (!v.local()) v.seek(at); }));
const tabs = byId('settings').querySelectorAll('.settings-nav button');
function showPane(id) {
  for (const tab of tabs) {
    const panel = byId(tab.getAttribute('aria-controls'));
    panel.hidden = panel.id !== id;
    tab.setAttribute('aria-pressed', String(!panel.hidden));
  }
}
for (const tab of tabs) tab.onclick = () => showPane(tab.getAttribute('aria-controls'));
function settings(open, pane) {
  if (pane) showPane(pane);
  if (open) {
    input?.releaseAll();
    dirty = true;
    byId('name').title = byId('name').textContent;
  }
  byId('settings').hidden = !open;
  byId('gear').setAttribute('aria-expanded', String(open));
}
byId('closeSettings').onclick = () => { settings(false); byId('gear').focus(); };
byId('gear').onclick = () => settings(byId('settings').hidden);
document.addEventListener('pointerdown', e => {
  if (!e.target.closest('#settings,#gear,dialog')) settings(false);
});
const ctx = canvas.getContext('2d', {alpha:false});
let viewer, memory, image, serial = 0, last = 0, dirty = true;
let ready;
const report = error => { byId('error').textContent = detail(error); };

// Only indexed stock maps need this table. It must match the setup code.
let stockIndices;
function loadStockIndices() {
  stockIndices ??= fetch('./classes.deflate', {
    integrity: 'sha256-__STOCK_INDICES_SHA256__',
  }).then(response => {
    if (!response.ok) throw Error(t("web.stock_load"));
    return response.arrayBuffer();
  }).then(buffer => new Uint8Array(buffer)).catch(error => {
    stockIndices = undefined;
    throw Error(t("web.stock_mismatch", {error:detail(error)}));
  });
  return stockIndices;
}

async function load(file) {
  consentDecision?.(false);
  programs?.cancelPreview();
  const request = ++serial;
  loadingReplay = true;
  try {
    await ready;
    file = await file;
    if (file && file.size > 32*1024*1024) throw Error(t("web.file_size"));
    const source = file || await fetch('./User/Games/demo.WAgame', {cache:'no-cache'});
    if (!file && !source.ok) throw Error(t("web.demo_failed"));
    const bytes = new Uint8Array(await source.arrayBuffer());
    if (request !== serial) return;
    const pending = new PendingReplay(bytes);
    const path = pending.map_path();
    let img;
    try {
      if (path) img = await resource(path);
    } catch (e) { pending.free(); throw e; }
    if (request !== serial) { pending.free(); return; }
    let next = pending.open(img ?? undefined);
    if (!next) {
      const indices = await loadStockIndices();
      if (request !== serial) return;
      next = new PendingReplay(bytes).open(img ?? undefined, indices);
      if (!next) throw Error(t("web.stock_rejected"));
    }
    programs?.stop();
    resetGraphicsChoice();
    input?.releaseAll();
    viewer?.free();
    display.attach(next);
    next.set_extrapolation_ms(Number(byId("extrapolation").value));
    viewer = next;
    input?.afterLoad();
    syncFocus();
    sound.reload();
    image = null;
    last = 0;
    dirty = true;
    report('');
    replayFileName = file?.name;
    refreshTitle();
    bar.reset();
    settings(false);
    await selectGraphics();
  } catch (error) {
    if (request === serial) {
      report(t('web.replay_error',{error:detail(error)}));
      if (!viewer) byId('state').textContent = t("web.open_first");
    }
  } finally {
    if(request===serial){loadingReplay=false;dirty=true;}
  }
}

let input, gpu, gpuCanvas, programs, programModule, replayFileName, loadingReplay = false;
const display = displaySettings(canvas.parentElement, (width, height) => {
  programs?.invalidate();
  for (const target of [canvas, gpuCanvas]) {
    if (!target) continue;
    target.width = width;
    target.height = height;
  }
  image = null;
}, () => { dirty = true; });
byId('extrapolation').oninput = e => {
  const ms = Number(e.target.value);
  viewer?.set_extrapolation_ms(ms);
  byId('extrapolationValue').textContent = ms + ' ms';
  programs?.invalidate();
  dirty = true;
};
byId('hudVisible').onchange = e => {
  if (viewer && e.target.checked !== viewer.hud_visible())
    command(v => v.dispatch_action('hud', 0, true, 0, false));
};
for (const button of byId('settings').querySelectorAll('[data-command]')) {
  const action = button.dataset.command;
  button.onclick = () => {
    command(v => action === 'chat' ? v.toggle_chat() : v.dispatch_action(action, 0, true, 0, false));
    if (action === 'weapon_panel' || action === 'chat') settings(false);
  };
}
function refreshTitle() {
  if (!viewer) return;
  byId('name').textContent = replayFileName || t("web.demo");
  document.title = t("web.active_title", {version:viewer.caption(),file:byId("name").textContent});
}

function visibleGraphics(value) {
  canvas.style.visibility = value ? '' : 'hidden';
  if (gpuCanvas) gpuCanvas.style.visibility = canvas.style.visibility;
}
const programStatus = byId('programState');
const stopProgram = byId('off');
stopProgram.onclick = async () => {
  packRequest++;
  consentDecision?.(false);
  programs?.stop();
  activeChoice = '';
  await selectGraphics();
};

const consent = byId('programConsent');
let consentDecision;
function askBeforeRunning(name) {
  consentDecision?.(false);
  byId('programConsentName').textContent = name;
  return new Promise(resolve => {
    consentDecision = run => {
      consentDecision = undefined;
      consent.close();
      resolve(run);
    };
    consent.showModal();
  });
}

byId('programConsentRun').onclick = () => consentDecision?.(true);
byId('programConsentCancel').onclick = () => consentDecision?.(false);
consent.oncancel = event => {
  event.preventDefault();
  consentDecision?.(false);
};
async function previewProgram(name, bytes, pack, transaction) {
  programModule ??= import('./graphics-runtime/program-graphics.mjs');
  const {graphicsPrograms} = await programModule;
  if (!transaction.valid()) return;
  programs ??= graphicsPrograms({
    scene: () => !viewer || loadingReplay || viewer.seeking() ? null : {
      owner: viewer, replay: serial, width: canvas.width, height: canvas.height, backend: Boolean(gpu),
    },
    viewer: () => viewer,
    redraw: () => { dirty = true; },
    text:t,
    status: message => { programStatus.textContent = message; },
    programButton: shown => { stopProgram.hidden = !shown; },
    selected: name => {
      byId('style').textContent = name;
      byId('packNotice').textContent = '';
      graphicsMenu.value = '';
      report('');
    },
    show: () => visibleGraphics(true),
    hide: () => visibleGraphics(false),
    paint,
  });
  await programs.preview(name, bytes, current => applyGraphics({...transaction, valid: current}, pack, true), transaction.valid);
}
function software(reason) {
  programs?.invalidate();
  const previous=gpu;
  gpu=null;
  previous?.close();
  gpuCanvas?.remove();
  canvas.hidden=false;
  dirty=true;
  if(reason)report(reason);
}
async function enableGpu(){
  programs?.invalidate();
  try{
    await ready;
    const candidate=canvas.cloneNode(false);
    gpu=await connect(candidate,canvas_shader(),(device,message)=>{
      if(gpu===device)software(message);
    });
    gpuCanvas=candidate;
    canvas.after(candidate);
    canvas.hidden=true;
    report('');
    dirty=true;
  }catch(e){software(e);}
}
function paint(now, contours) {
  const prepare = () => {
    if (contours) viewer.prepare_contours(canvas.width, canvas.height, contours);
  };
  if(gpu){
    try{
      prepare();
      gpu.draw(viewer,memory,now);
      return;
    } catch(e){software(e);}
  }
  const {width, height} = canvas;
  prepare();
  const ptr = viewer.draw(width,height);
  if (!image || image.width !== width || image.height !== height ||
      image.data.buffer !== memory.buffer || image.data.byteOffset !== ptr) {
    image = new ImageData(new Uint8ClampedArray(memory.buffer,ptr,width*height*4),width,height);
  }
  ctx.putImageData(image,0,0);
}

function frame(now) {
  requestAnimationFrame(frame);
  if (byId('gameSetup').open) { last=0; return; }
  if (!viewer || document.hidden) return;
  const delta = last ? Math.min(250,now-last) : 0;
  last = now;
  try {
    bar.update(viewer,now);
    if (viewer.ease_camera(delta)) dirty = true;
    if (!dirty && viewer.paused() && !viewer.seeking() && !viewer.hud_repaint()) return;
    const start = performance.now();
    const wasLocal = viewer.local();
    viewer.tick(now, delta, viewer.seeking()?7:40);
    while (viewer.seeking() && performance.now()-start < 8) viewer.tick(now,0,7);
    if (wasLocal && !viewer.local()) {
      input?.releaseAll();
      sound.reset();
      sound.level();
    }
    if (viewer.error()) { sound.reset(); report(t('web.playback_error',{error:viewer.error()})); }
    else {
      sound.play(viewer);
      if (programs?.overrides()) programs.paint(now);
      else if (viewer.graphics_name()) paint(now);
    }
    const local = viewer.local(), paused = viewer.paused() || viewer.ended();
    input?.update();
    if (!byId('settings').hidden) {
      const shown = viewer.hud_visible();
      byId('hudVisible').checked = shown;
      byId('hudScale').disabled = !shown;
    }
    const play = byId('play');
    play.title = t(viewer.ended() && !local ? 'toolbar.restart' : paused ? 'toolbar.play' : 'toolbar.pause');
    play.setAttribute('aria-label', play.title);
    play.querySelector('path').setAttribute('d', paused ? 'M6 3v14l11-7z' : 'M5 4h3v12H5zm7 0h3v12h-3z');
    play.disabled = local && viewer.ended();
    byId('events').inert = local;
    for (const id of ['previous','turn','seek','speed']) byId(id).disabled = local;
    byId('take').disabled = !local && !viewer.can_take_over();
    byId('take').querySelector('span').textContent = t(local ? 'toolbar.return_short' : 'toolbar.take_over');
    byId('take').title = t(local ? 'web.return' : 'web.take_over');
    byId('take').setAttribute('aria-label',byId('take').title);
    byId('speed').textContent = viewer.rate()+'×';
    byId('position').textContent = time(viewer.position());
    byId('seek').setAttribute('aria-valuetext',time(viewer.position()));
    byId('length').textContent = (viewer.exact()?'':'≈')+time(viewer.length());
    if (!viewer.seeking()) byId('seek').value = viewer.position();
    const warning = viewer.warning();
    byId('warning').hidden = !warning;
    byId('warning').textContent = warning;
    byId('state').textContent = t(viewer.error() ? 'web.stopped' : viewer.ended() ? 'web.ended' :
      viewer.seeking() ? 'web.seeking' : viewer.paused() ? 'web.paused' : 'web.playing');
    dirty = false;
  } catch (error) {
    report(t('web.draw_error',{error:detail(error)}));
    sound.stop();
    viewer.free();
    viewer = null;
    byId('state').textContent = t('web.stopped');
  }
}
function command(action) {
  if (!viewer) return;
  programs?.invalidate();
  report('');
  sound.reset();
  action(viewer);
  display.remember(viewer);
  dirty = true;
}
byId('open').onclick = () => byId('file').click();
byId('file').onchange = e => {
  if (e.target.files.length) {
    byId('open').blur();
    load(e.target.files[0]);
  }
  e.target.value = '';
};
byId('play').onclick = () => { input?.releaseAll(); command(v => v.toggle()); };
byId('speed').onclick = () => command(v => v.speed());
byId('take').onclick = () => {
  input?.releaseAll();
  command(v => v.take_over());
  sound.level();
  byId('take').blur();
};
byId('previous').onclick = () => command(v => v.previous_turn());
byId('turn').onclick = () => command(v => v.skip_turn());
byId('seek').oninput = e => command(v => {
  const position = e.target.valueAsNumber;
  if (position === Number(e.target.max)) v.seek_end();
  else v.seek(position);
});
function syncFocus(event) {
  const active = event?.type !== 'blur' && !document.hidden && document.hasFocus();
  if (!active) {
    input?.releaseAll();
    sound.reset();
  }
  viewer?.set_window_active(active);
  last = 0;
  dirty = true;
}
window.addEventListener('blur', syncFocus);
window.addEventListener('focus', syncFocus);
document.addEventListener('visibilitychange', () => { syncFocus(); sound.visibility(); });
document.ondragover = e => e.preventDefault();
document.ondrop = e => {
  e.preventDefault();
  if (byId('gameSetup').open) return;
  const file = e.dataTransfer.files[0];
  if (file && /\.wagame$/i.test(file.name)) load(file);
};
let chatDrag;
function canvasY(e) {
  const box = e.target.getBoundingClientRect();
  const scale = Math.min(box.width/canvas.width,box.height/canvas.height);
  return Math.round((e.clientY-box.top-box.height/2)/scale+canvas.height/2);
}
document.addEventListener('pointerdown', e => {
  if (!viewer || e.button !== 0 || !e.target.matches('canvas')) return;
  const edge = viewer.chat_height(canvas.height);
  const y = canvasY(e);
  if (edge === undefined || Math.abs(y-edge)>5) return;
  e.target.setPointerCapture(e.pointerId);
  chatDrag = {id:e.pointerId, offset:y-edge};
  e.preventDefault();
});
document.addEventListener('pointermove', e => {
  if (viewer && chatDrag?.id === e.pointerId && e.target.matches('canvas')) {
    viewer.chat_drag(canvasY(e)-chatDrag.offset,canvas.height);
    dirty = true;
  }
});
document.addEventListener('lostpointercapture', () => {
  if (chatDrag && viewer) display.remember(viewer);
  chatDrag = undefined;
});
let packRequest = 0;
let loadedCatalog;
let activeChoice = '';
let preferredChoice;
try { preferredChoice = localStorage.getItem('openworms.graphics') || undefined; } catch {}
let originalGraphics = false;
let imported;
const localChoice = ':imported';
const graphicsMenu = byId('graphicsCatalog');
const rootGraphics = new URL('./User/Mods/Graphics/', document.baseURI);
const noGraphics = () => t('notice.no_graphics');
function showGraphicsChoices() {
  const prompt = new Option(t('web.choose_graphics'), '');
  prompt.disabled = true;
  const options = (loadedCatalog?.packs ?? []).map(pack => new Option(pack.name, pack.id));
  if (imported) options.push(new Option(t("web.local_graphics", {name:imported.name}), localChoice));
  graphicsMenu.replaceChildren(prompt, ...options);
  graphicsMenu.value = activeChoice;
}
function configureGraphics(name, note = '') {
  byId('style').textContent = name || '';
  byId('packNotice').textContent = note;
  canvas.style.visibility = name ? '' : 'hidden';
  if (gpuCanvas) gpuCanvas.style.visibility = canvas.style.visibility;
  dirty = true;
}
function resetGraphicsChoice() {
  packRequest++;
  activeChoice = '';
  graphicsMenu.value = activeChoice;
  configureGraphics('', noGraphics());
}
const browserLibrary = library(async read => {
  if (programs?.overrides()) throw Error(t("web.stop_program_first"));
  if (!viewer || loadingReplay) throw Error(t('web.open_first'));
  if (!await selectGraphics('legacy', true, {read, hasArtwork:true})) return false;
  originalGraphics = true;
  cachedSource = resource;
  return true;
}, () => sound.folderReady(), () => {
  if (activeChoice === 'minimal') setActiveChoice('minimal', graphicsMenu.selectedOptions[0].textContent, true);
});
const {resource} = browserLibrary;
const sound = matchSound(byId('sound'),byId('volume'),()=>viewer,browserLibrary.audioReader,report,SoundFiles);
// Restoring a folder may happen before the browser allows audio playback.
for (const event of ['pointerdown','pointerup','keydown']) {
  document.addEventListener(event, sound.unlock, true);
}
async function readCatalog() {
  const response = await fetch(new URL('catalog.json', rootGraphics));
  if (response.status === 404) return null;
  if (!response.ok) throw Error(t("web.graphics_catalog_read"));
  const catalog = await response.json();
  if (!catalog || catalog.version !== 2 || !Array.isArray(catalog.packs) || catalog.packs.length > 128)
    throw Error(t("web.graphics_catalog_bad"));
  const ids = new Set(), folders = new Set(), encoder = new TextEncoder();
  const validKey = key => typeof key === 'string' && key.length >= 1 && key.length <= 48 &&
    !/[^a-z0-9-]/.test(key);
  for (const pack of catalog.packs) {
    if (!pack || !validKey(pack.id) || !validKey(pack.folder) ||
        typeof pack.name !== 'string' || !pack.name.trim() || encoder.encode(pack.name.trim()).length > 80 ||
        ids.has(pack.id) || folders.has(pack.folder)) throw Error(t("web.graphics_catalog_entry"));
    ids.add(pack.id);
    folders.add(pack.folder);
  }
  if (catalog.packs.length && !ids.has(catalog.default_id)) throw Error(t("web.graphics_catalog_default"));
  return catalog;
}

function graphicsRequest(isCurrent = () => true) {
  consentDecision?.(false);
  const current = viewer, request = ++packRequest, replay = serial;
  return {current, valid: () => request === packRequest && replay === serial && current === viewer && isCurrent()};
}

let cachedViewer, cachedSource;
async function applyGraphics({current, valid}, pack, preview = false, read = resource) {
  if (!valid()) return false;
  if (current !== cachedViewer || read !== cachedSource) {
    current.clear_graphics_resources();
    cachedViewer = current;
    cachedSource = read;
  }
  while (valid()) {
    const paths = preview ? current.stage_graphics(pack) : current.load_graphics(pack);
    if (!paths.length) return true;
    for (const path of paths) {
      const bytes = await read(path);
      if (!valid()) return false;
      current.supply_graphics_resource(path, bytes ?? undefined);
    }
  }
  return false;
}

function setActiveChoice(choice, name, remember) {
  activeChoice = choice;
  if (remember) {
    preferredChoice = choice;
    try {
      localStorage.setItem('openworms.graphics', choice);
    } catch {}
  }
  showGraphicsChoices();
  programs?.stop();
  configureGraphics(name);
  report('');
}

async function selectGraphics(id, remember = false, folder) {
  if (!viewer) return false;
  if (id === 'legacy' && !folder && !originalGraphics) {
    input?.releaseAll();
    if (await browserLibrary.restoreGame()) return true;
    browserLibrary.promptGame(activeChoice === 'minimal');
    return false;
  }
  programs?.cancelPreview();
  const transaction = graphicsRequest(folder?.isCurrent);
  const read = folder?.read ?? resource;
  const hasArtwork = folder?.hasArtwork ?? originalGraphics;
  try {
    const choice = id ?? preferredChoice;
    if (choice === localChoice && imported) {
      try {
        if (!await applyGraphics(transaction, imported.pack, false, read) || !transaction.valid()) return false;
        setActiveChoice(localChoice, imported.name, remember);
        return true;
      } catch (error) {
        throw Error(imported.source + ': ' + (error.message ?? error));
      }
    }
    if (loadedCatalog === undefined) {
      loadedCatalog = await readCatalog();
      showGraphicsChoices();
    }
    if (!transaction.valid()) return false;
    if (!loadedCatalog?.packs.length) {
      if (!activeChoice) report(noGraphics());
      return false;
    }
    const catalog = loadedCatalog;
    const requested = choice ?? (hasArtwork ? 'legacy' : catalog.default_id);
    const entries = new Map(catalog.packs.map(pack => [pack.id, pack]));
    const wanted = entries.get(requested);
    const defaults = [hasArtwork ? entries.get('legacy') : undefined,
      entries.get('minimal'), entries.get(catalog.default_id), ...catalog.packs];
    const candidates = !id && (!wanted || requested === 'legacy')
      ? [...new Set([wanted, ...defaults].filter(entry => entry && (hasArtwork || entry.id !== 'legacy')))]
      : [wanted].filter(Boolean);
    let error = wanted ? undefined : t("web.graphics_missing", {name:requested});
    for (const entry of candidates) {
      try {
        if (!folder && entry.id === activeChoice && !programs?.overrides()) {
          if (remember) setActiveChoice(entry.id, entry.name, true);
          return true;
        }
        const response = await fetch(new URL(entry.folder + '/pack.toml', rootGraphics));
        if (!response.ok) throw Error(t("web.graphics_manifest_missing"));
        const text = await response.text();
        if (!transaction.valid()) return false;
        const pack = GraphicsSource.catalog_manifest(text);
        try {
          if (pack.id() !== entry.id || pack.name() !== entry.name)
            throw Error(t("web.graphics_manifest_mismatch"));
          if (!await applyGraphics(transaction, pack, false, read) || !transaction.valid()) return false;
          setActiveChoice(entry.id, entry.name, remember);
          if (entry.id !== requested && (choice || error))
            configureGraphics(entry.name, t('notice.graphics_unavailable',{requested:wanted?.name ?? requested,active:entry.name}));
          return true;
        } finally { pack.free(); }
      } catch (failure) {
        error = entry.name + ': ' + (failure.message ?? failure);
      }
    }
    throw Error(error ?? t("notice.no_graphics"));
  } catch (error) {
    if (!transaction.valid()) return false;
    if (folder) throw error;
    if (!activeChoice) configureGraphics('', t("web.graphics_off"));
    report(error.message ?? error);
    return false;
  }
}

graphicsMenu.onchange = event => {
  const id = event.target.value;
  graphicsMenu.value = activeChoice;
  if (id) selectGraphics(id, true);
};
async function importGraphics(file, source = file.name, moduleFile) {
  if (!viewer) return;
  programs?.cancelPreview();
  const transaction = graphicsRequest();
  let pack;
  try {
    const zip = file.name.toLowerCase().endsWith('.zip');
    if (file.size > (zip ? 32<<20 : 64<<10)) throw Error(t("web.graphics_size"));
    const data = zip ? new Uint8Array(await file.arrayBuffer()) : await file.text();
    if (!transaction.valid()) return;
    pack = zip ? GraphicsSource.archive(data) : GraphicsSource.folder_manifest(data);
    if (pack.programmable()) {
      let bytes = pack.take_program();
      if (!zip) {
        if (!moduleFile || moduleFile.size < 8 || moduleFile.size > 65536)
          throw Error(t("web.graphics_folder_incomplete"));
        bytes = new Uint8Array(await moduleFile.arrayBuffer());
      }
      if (!transaction.valid()) return;
      const name = pack.name();
      if (await askBeforeRunning(name) && transaction.valid())
        await previewProgram(name, bytes, pack, transaction);
      return;
    }
    if (await applyGraphics(transaction, pack) && transaction.valid()) {
      imported?.pack.free();
      imported = {pack, name: pack.name(), source};
      localData.put('graphicsPack', {zip, data, source}).catch(error =>
        globalThis.openWormsLocale.preferenceStatus(t('notice.preference_not_saved',{error:detail(error)})));
      pack = undefined;
      setActiveChoice(localChoice, imported.name, true);
    }
  } catch (error) {
    if (transaction.valid()) report(source + ': ' + (error.message ?? error));
  } finally { pack?.free(); }
}
byId('manifest').onclick=()=>byId('packFile').click();
byId('packFile').onchange=e=>{
  const files=Array.from(e.target.files);
  e.target.value='';
  if (!files.length) return;
  if (files.length===1 && /\.(toml|zip)$/i.test(files[0].name)) {
    importGraphics(files[0]);
    return;
  }
  const manifest=files.find(file=>/^pack\.toml$/i.test(file.name));
  const module=files.find(file=>/^draw\.wasm$/i.test(file.name));
  if (files.length!==2 || !manifest || !module) return report(t('web.graphics_folder_incomplete'));
  importGraphics(manifest,manifest.name,module);
};
async function restorePack() {
  let pack;
  try {
    const saved = await localData.get('graphicsPack');
    if (!saved) return;
    const {zip, data, source} = saved;
    pack = zip ? GraphicsSource.archive(data) : GraphicsSource.folder_manifest(data);
    if (pack.programmable()) return;
    imported = {pack, name: pack.name(), source};
    pack = undefined;
  } catch (error) {
    globalThis.openWormsLocale.preferenceStatus(detail(error));
  } finally {
    pack?.free();
    if (!imported && preferredChoice === localChoice) preferredChoice = undefined;
  }
}

byId('changeFolder').onclick = () => {
  settings(false);
  browserLibrary.promptGame(false);
};
export async function start() {
  ready = init().then(wasm => { memory = wasm.memory; });
  await ready;
  await preferences(set_viewer_language, () => {
    viewer?.refresh_preferences();
    refreshTitle();
    showGraphicsChoices();
    sound.relabel();
    bar.relabel(viewer);
    dirty = true;
  });
  input = controls({
    current: () => viewer, draggingChat: () => Boolean(chatDrag), command, refresh: () => sound.level(), settings, canvas, dirty: () => { dirty = true; },
    graphics: () => {
      const options = [...graphicsMenu.options].filter(option => !option.disabled);
      if (!options.length) return;
      const at = options.findIndex(option => option.value === activeChoice);
      return selectGraphics(options[(at+1)%options.length].value,true);
    },
  });
  display.start(() => viewer);
  const [reader] = await Promise.all([browserLibrary.restoreReader(), restorePack()]);
  originalGraphics = !!reader;
  await load();
  if (new URLSearchParams(location.search).has('webgpu')) await enableGpu();
  if (viewer && originalGraphics) sound.folderReady();
  if (viewer && (!preferredChoice || preferredChoice === 'legacy') && activeChoice !== 'legacy') {
    originalGraphics = false;
    browserLibrary.promptGame(activeChoice === 'minimal');
  }
  requestAnimationFrame(frame);
}
