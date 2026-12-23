// SPDX-License-Identifier: 0BSD
import {camera_modes, camera_pan_binding, camera_acceleration} from './openworms_web.js';

export function cameraControls(current, canvas, dirty, draggingChat) {
  const menu = document.getElementById('cameraMode');
  const pref = 'openworms.freeCamera';
  let drag, previous, choice;
  try { choice = localStorage.getItem(pref); } catch {}
  function relabel() {
    const modes = camera_modes();
    menu.replaceChildren();
    for (let i=0; i<modes.length; i+=3) {
      const [value,label,isDefault] = modes.slice(i,i+3);
      menu.add(new Option(label, value, false, isDefault==='true'));
    }
    if ([...menu.options].some(o=>o.value===choice)) menu.value = choice;
  }
  relabel();
  globalThis.openWormsLocale.onLanguage(relabel);
  const free = () => menu.value==='true';
  function cancel() {
    previous = undefined;
    if (!drag) return;
    const {target,id} = drag;
    drag = undefined;
    if (target.hasPointerCapture(id)) target.releasePointerCapture(id);
    current()?.camera_motion(free(),false,0,0,1);
    dirty();
  }
  menu.onchange = () => {
    cancel();
    choice = menu.value;
    try { localStorage.setItem(pref,choice); } catch {}
    menu.blur();
  };
  function position(e) {
    const box = e.target.getBoundingClientRect();
    const scale = Math.min(box.width/canvas.width,box.height/canvas.height);
    return {
      x:Math.round((e.clientX-box.left-box.width/2)/scale+canvas.width/2),
      y:Math.round((e.clientY-box.top-box.height/2)/scale+canvas.height/2),
    };
  }
  const usable = e => !e.defaultPrevented && !draggingChat() && e.target.matches('canvas');
  const factor = e => free() ? 1 : camera_acceleration(e.shiftKey,e.ctrlKey,e.altKey,e.buttons);
  document.addEventListener('pointerdown', e => {
    const v = current();
    if (!v || !usable(e) || drag) return;
    const {x,y} = position(e);
    if (e.button===0 && !v.paused() && v.point(x,y,true)) return;
    if (e.pointerType==='touch' || !v.camera_can_pan(x,y)) return;
    const code = ['PointerLeft','PointerMiddle','PointerRight'][e.button];
    if (!code || !camera_pan_binding(free(),code,e.shiftKey,e.ctrlKey,e.altKey)) return;
    e.target.setPointerCapture(e.pointerId);
    drag = {target:e.target,id:e.pointerId,x,y,mask:[1,4,2][e.button]};
    v.camera_motion(free(),true,0,0,1);
    e.preventDefault();
  });
  document.addEventListener('pointermove', e => {
    const v = current();
    if (!v || !usable(e)) { previous=undefined; return; }
    const p = position(e);
    if (drag) {
      if (drag.id!==e.pointerId) return;
      if (!(e.buttons & drag.mask)) { cancel(); return; }
      v.camera_motion(free(),true,p.x-drag.x,p.y-drag.y,factor(e));
      Object.assign(drag,p);
      dirty();
      return;
    }
    const last = previous;
    previous = p;
    if (v.paused() || v.point(p.x,p.y,false) || free() || e.altKey ||
        !last || e.pointerType==='touch' || !v.camera_can_pan(p.x,p.y)) return;
    const speed = factor(e);
    v.camera_motion(false,false,(p.x-last.x)*speed,(p.y-last.y)*speed,1);
    dirty();
  });
  document.addEventListener('pointerout', () => { previous=undefined; });
  for (const type of ['pointerup','pointercancel','lostpointercapture']) {
    document.addEventListener(type, e => { if (drag?.id===e.pointerId) cancel(); });
  }
  return {free, cancel, toggle() {
    menu.value = String(!free());
    menu.dispatchEvent(new Event('change'));
  }};
}
