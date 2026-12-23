// SPDX-License-Identifier: 0BSD
import {cameraControls} from './camera.js';
import {input_action, input_hints, set_viewer_bindings} from './openworms_web.js';

const {text:t, detail, onLanguage, preferenceStatus} = globalThis.openWormsLocale;
const byId = id => document.getElementById(id);
const controlPref = 'openworms.controls';
const seekPref = 'openworms.seekStep';
const MAX_BYTES = 64 * 1024;
const defaultStep = 250;

export function controls({current, command, refresh, settings, graphics, canvas, dirty, draggingChat}) {
  const held = new Map(), active = new Map();
  let zeroHeld = false;
  let seekStep = defaultStep;
  let lastLocal;
  try {
    const saved = Number(localStorage.getItem(seekPref));
    if (Number.isInteger(saved) && saved > 0 && saved <= 10000) seekStep = saved;
  } catch {}
  function showHints() {
    const local = !!current()?.local();
    const hints = input_hints(local);
    const list = byId('bindingHints');
    const rows = new DocumentFragment();
    for (let i=0; i<hints.length; i+=3) {
      const [id,keys,sharedLabel] = hints.slice(i,i+3);
      if (id === 'unlock_pointer') byId('playerUnlockKey').textContent = keys;
      const label = t('web.help.'+id) || sharedLabel;
      if (!label) continue;
      const row = document.createElement('li');
      const code = document.createElement('kbd');
      code.innerText = keys;
      row.append(code, ' ', label);
      row.dataset.action = id;
      rows.append(row);
    }
    list.replaceChildren(rows);
    for (const button of document.querySelectorAll('[data-command]')) {
      button.querySelector('kbd')?.remove();
      const action = button.dataset.command;
      const key = list.querySelector('[data-action="' + action + '"] kbd');
      if (key) button.append(key.cloneNode(true));
    }
  }
  function release(token) {
    const binding = held.get(token);
    if (!binding) return false;
    held.delete(token);
    const identity = binding.join(':');
    const count = active.get(identity) - 1;
    if (count > 0) active.set(identity,count);
    else {
      active.delete(identity);
      current()?.dispatch_action(binding[0],binding[1],false,seekStep,false);
    }
    return true;
  }
  function releaseHeld() {
    held.clear();
    active.clear();
    zeroHeld = false;
    current()?.release_keys();
  }
  function releaseAll() {
    camera.cancel();
    releaseHeld();
  }
  function press(id, index, mode, token, shift=false) {
    if (mode === 'hold') {
      if (held.has(token)) return;
      const identity = [id,index].join(':');
      const count = active.get(identity) ?? 0;
      if (!count) current()?.dispatch_action(id,index,true,seekStep,shift);
      active.set(identity,count+1);
      held.set(token,[id,index]);
    } else {
      if (id === 'unlock_pointer') { camera.cancel(); return; }
      if (id === 'open') { releaseAll(); byId('file').click(); return; }
      if (id === 'help') { settings(byId('settings').hidden || byId('controlsPane').hidden, 'controlsPane'); return; }
      if (id === 'graphics') { graphics(); return; }
      if (id === 'take_over') releaseAll();
      if (id === 'replay_shot' || id === 'play_pause') releaseHeld();
      command(viewer => viewer.dispatch_action(id,index,true,seekStep,shift));
      if (id === 'take_over') refresh();
    }
  }
  function finishBindings(source) {
    set_viewer_bindings(source);
    releaseAll();
    current()?.refresh_preferences();
    showHints();
  }
  const camera = cameraControls(current, canvas, dirty, draggingChat, locked => {
    releaseHeld();
    if (locked) {
      settings(false);
    }
  });
  let saved;
  try { saved = localStorage.getItem(controlPref) ?? undefined; } catch {}
  try { finishBindings(saved); }
  catch (error) {
    finishBindings(undefined);
    preferenceStatus(t('web.controls_invalid_saved',{error:detail(error)}));
  }
  onLanguage(() => {
    showHints();
    for (const button of byId('touchControls').querySelectorAll('[data-touch]')) {
      labelTouch(button);
    }
  });
  byId('bindingsImport').onclick = () => byId('bindingsFile').click();
  byId('bindingsFile').onchange = async event => {
    const file = event.target.files[0];
    event.target.value = '';
    if (!file) return;
    try {
      if (file.size > MAX_BYTES) throw Error(t('web.controls_size'));
      const source = new TextDecoder('utf-8',{fatal:true}).decode(await file.arrayBuffer());
      finishBindings(source);
      try { localStorage.setItem(controlPref,source); }
      catch (error) {
        preferenceStatus(t('notice.preference_not_saved',{error:detail(error)}));
        return;
      }
      preferenceStatus(t('web.controls_applied'));
    } catch (error) {
      preferenceStatus(t('web.controls_rejected',{error:detail(error)}));
    }
  };
  byId('bindingsReset').onclick = () => {
    finishBindings(undefined);
    try { localStorage.removeItem(controlPref); }
    catch (error) { preferenceStatus(t('notice.preference_not_saved',{error:detail(error)})); return; }
    preferenceStatus(t('web.controls_applied'));
  };

  function resolve(event, code) {
    return input_action(code,!!event.shiftKey,!!event.ctrlKey,!!event.altKey,zeroHeld,!!current()?.local());
  }
  function chatInput(event, viewer) {
    if (!viewer) return false;
    if (viewer.chat_editing()) {
      // Chat editing uses text, not physical key codes or gameplay bindings.
      const char = ({Enter:'\r',Escape:'\x1b',Backspace:'\b'})[event.key] ?? event.key;
      if (!event.ctrlKey && !event.altKey && [...char].length === 1) viewer.chat_input(char);
      // Also consume unbound chat editing/navigation keys so they cannot steer the match.
      dirty();
      return true;
    }
    if (!event.ctrlKey && !event.altKey && viewer.chat_height(canvas.height) !== undefined &&
        (event.key === '/' || !viewer.local() && event.key === 'Enter')) {
      releaseHeld();
      viewer.chat_input('/');
      dirty();
      return true;
    }
    return false;
  }
  document.addEventListener('keydown', event => {
    if (event.defaultPrevented || event.isComposing || event.metaKey || event.getModifierState('AltGraph')) return;
    const target = event.target;
    const [id,num,mode] = resolve(event,event.code);
    if (id === 'unlock_pointer' && camera.locked()) {
      camera.cancel();
      event.preventDefault();
      return;
    }
    current()?.flush_camera_motion();
    if (target.closest('#settings') && !target.closest('dialog[open]')) {
      if (event.key === 'Escape' && !byId('settings').hidden) {
        settings(false);
        byId('gear').focus();
        event.preventDefault();
      }
      return;
    }
    if (target.closest('dialog[open], input, textarea, select, [contenteditable]:not([contenteditable=false])')) return;
    if (target.closest('button, a[href], summary') && ['Space','Enter'].includes(event.code)) return;
    if (chatInput(event,current())) {
      event.preventDefault();
      return;
    }
    // Escape closes the active panel before invoking any game command.
    if (event.code === 'Escape' && !byId('settings').hidden) {
      settings(false);
      event.preventDefault();
      return;
    }
    if (event.code === 'Digit0') zeroHeld = true;
    if (!id) return;
    if (!event.repeat || mode === 'repeat') press(id,Number(num),mode,event.code,event.shiftKey);
    event.preventDefault();
  });
  document.addEventListener('keyup', event => {
    current()?.flush_camera_motion();
    if (event.code === 'Digit0') zeroHeld = false;
    if (release(event.code)) event.preventDefault();
  });
  document.addEventListener('focusin',event => {
    if (event.target.closest('input,textarea,select,[contenteditable]')) releaseAll();
  });
  document.addEventListener('visibilitychange',() => {
    if (document.hidden) releaseAll();
  });
  window.addEventListener('blur', () => {
    releaseAll();
    if (current()?.local()) command(viewer => viewer.pause(true));
  });

  function onCanvas(event) { return camera.locked() || event.target.matches('canvas'); }
  document.addEventListener('pointerdown', event => {
    if (!onCanvas(event) || event.defaultPrevented || event.pointerType==='touch') return;
    const code = ['PointerLeft','PointerMiddle','PointerRight'][event.button];
    if (!code) return;
    const [id,num,mode] = resolve(event,code);
    if (!id) return;
    if (mode === 'hold' && !camera.locked()) event.target.setPointerCapture(event.pointerId);
    press(id,Number(num),mode,event.pointerId+':'+event.button,event.shiftKey);
    event.preventDefault();
  });
  document.addEventListener('contextmenu', event => {
    if (camera.locked() || onCanvas(event) && resolve(event,'PointerRight').length) event.preventDefault();
  });
  function releasePointer(event) {
    for (const token of held.keys()) {
      if (token.startsWith(event.pointerId+':')) release(token);
    }
  }
  document.addEventListener('pointerup', releasePointer);
  document.addEventListener('lostpointercapture', releasePointer);
  document.addEventListener('pointermove', event => {
    for (const [button,mask] of [[0,1],[1,4],[2,2]]) {
      if (!(event.buttons & mask)) release(event.pointerId+':'+button);
    }
  });
  document.addEventListener('pointercancel',() => releaseAll());
  document.addEventListener('wheel', event => {
    if (!onCanvas(event) || !event.deltaY || event.defaultPrevented || event.ctrlKey) return;
    current()?.flush_camera_motion();
    const [id,num,mode] = resolve(event,event.deltaY<0?'WheelUp':'WheelDown');
    if (!id || mode === 'hold') return;
    press(id,Number(num),mode,'wheel',event.shiftKey);
    event.preventDefault();
  },{passive:false});

  function labelTouch(button) {
    const {touch,index} = button.dataset;
    const label = t('web.touch.'+touch, {group:touch==='weapon_group'?+index+1:touch==='fuse_or_herd'?(+index+1)%10:index}) || t('help.action.'+touch);
    button.textContent = label;
    const description = t('web.touch.label.'+touch) || t('help.action.'+touch) || label;
    button.title = description;
    button.setAttribute('aria-label', touch==='weapon_group'||touch==='fuse_or_herd'?label+' · '+description:description);
  }
  function touch(id, index=0, mode='hold', parent=byId('touchMain')) {
    const button = document.createElement('button');
    button.type = 'button';
    button.dataset.touch = id;
    button.dataset.index = index;
    labelTouch(button);
    button.addEventListener('pointerdown',event => {
      if (event.pointerType==='mouse' && event.button !== 0) return;
      button.setPointerCapture(event.pointerId);
      press(id,index,mode,'touch:'+event.pointerId);
      event.preventDefault();
    });
    button.addEventListener('lostpointercapture',event => release('touch:'+event.pointerId));
    button.onclick = event => {
      if (event.detail !== 0) return;
      press(id,index,mode,'touch-key:'+id+':'+index);
      release('touch-key:'+id+':'+index);
    };
    parent.append(button);
  }
  for (const id of ['move_left','move_right','aim_up','aim_down','jump_forward','fire']) touch(id);
  for (const id of ['jump_vertical','select_worm','lock_facing','utilities','thought_bubble','bounce_min','bounce_max']) touch(id,0,'hold',byId('touchMore'));
  for (const id of ['weapon_panel','replay_shot','chat_show','chat_hide']) touch(id,0,'',byId('touchMore'));
  for (let index=0; index<12; index++) touch('weapon_group',index,'hold',byId('touchWeapons'));
  for (let index=0; index<10; index++) touch('fuse_or_herd',index,'hold',byId('touchFuse'));

  return {
    releaseAll,
    afterLoad() {
      releaseAll();
      current()?.refresh_preferences();
      showHints();
    },
    update() {
      camera.update();
      const local = !!current()?.local();
      if (lastLocal !== local) {
        lastLocal = local;
        byId('touchControls').hidden = !local;
        showHints();
      }
    },
  };
}
