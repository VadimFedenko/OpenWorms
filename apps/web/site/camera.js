// SPDX-License-Identifier: 0BSD
import {camera_pan_binding, camera_acceleration} from './openworms_web.js';

export function cameraControls(current, canvas, dirty, draggingChat, onLockChange) {
  const stage = canvas.parentElement;
  const controls = document.getElementById('playerControls');
  const overlay = document.getElementById('playerLock');
  const cursor = document.getElementById('inventoryCursor');
  const notice = document.getElementById('pointerNotice');
  const {text:t} = globalThis.openWormsLocale;
  let wanted = false, locked = false, panButton, remainder = [0,0];
  let hoveringInventory = false;
  const targetCanvas = () => stage.querySelector('canvas:not([hidden])') || canvas;
  function geometry() {
    const box = targetCanvas().getBoundingClientRect();
    const scale = Math.min(box.width/canvas.width,box.height/canvas.height);
    return {box,scale};
  }
  function position(e) {
    const {box,scale} = geometry();
    return {
      x:Math.round((e.clientX-box.left-box.width/2)/scale+canvas.width/2),
      y:Math.round((e.clientY-box.top-box.height/2)/scale+canvas.height/2),
    };
  }
  function setLocked(value) {
    if (locked === value) return;
    locked = value;
    if (value) stage.focus({preventScroll:true});
    panButton = undefined;
    hoveringInventory = false;
    remainder = [0,0];
    current()?.set_pointer_locked(value);
    controls.inert = value;
    overlay.hidden = !value;
    document.getElementById('settings').inert = value;
    document.getElementById('touchControls').inert = value;
    stage.classList.toggle('pointer-locked',value);
    cursor.hidden = true;
    onLockChange(value);
    dirty();
  }
  function cancel() {
    wanted = false;
    if (document.pointerLockElement === stage) document.exitPointerLock();
    setLocked(false);
  }
  function failed() {
    wanted = false;
    setLocked(false);
    notice.textContent = t('web.pointer_lock_failed');
    notice.hidden = false;
  }
  function capture() {
    if (wanted || locked) return;
    if (typeof stage.requestPointerLock !== 'function') { failed(); return; }
    wanted = true;
    notice.hidden = true;
    stage.focus({preventScroll:true});
    try {
      const request = stage.requestPointerLock();
      request?.catch(() => { if (wanted) failed(); });
    } catch { failed(); }
  }
  document.addEventListener('pointerlockchange', () => {
    if (document.pointerLockElement === stage) {
      if (wanted && current()) setLocked(true);
      else document.exitPointerLock();
    } else {
      wanted = false;
      setLocked(false);
    }
  });
  document.addEventListener('pointerlockerror', () => { if (wanted) failed(); });
  document.addEventListener('pointerdown', e => {
    const v = current();
    if (!v || e.defaultPrevented || draggingChat()) return;
    if (locked) {
      if (e.pointerType === 'touch') return;
      v.flush_camera_motion();
      if (e.button===0 && v.relative_click()) { e.preventDefault(); dirty(); return; }
      const code = ['PointerLeft','PointerMiddle','PointerRight'][e.button];
      if (panButton === undefined && !v.inventory_active() && code && camera_pan_binding(code,e.shiftKey,e.ctrlKey,e.altKey,v.local())) {
        panButton = e.button;
        v.camera_pan_button(true);
        e.preventDefault();
      }
      dirty();
      return;
    }
    if (!e.target.matches('canvas') || e.button !== 0) return;
    const {x,y} = position(e);
    if (v.inventory_contains(x,y) || e.pointerType==='touch') {
      if (v.point(x,y,true)) { e.preventDefault(); dirty(); }
      return;
    }
    if (!v.camera_can_pan(x,y)) return;
    if (!v.graphics_name() || v.error()) return;
    capture();
    e.preventDefault();
  });
  document.addEventListener('mousemove', e => {
    const v = current();
    if (!v || !locked) return;
    if (panButton !== undefined && !(e.buttons & [1,4,2][panButton])) {
      panButton = undefined;
      v.camera_pan_button(false);
    }
    const {scale} = geometry();
    if (!(scale > 0)) return;
    const x = e.movementX/scale + remainder[0], y = e.movementY/scale + remainder[1];
    const dx = Math.trunc(x), dy = Math.trunc(y);
    remainder = [x-dx,y-dy];
    v.camera_motion(dx,dy,camera_acceleration(e.shiftKey,e.ctrlKey,e.altKey,e.buttons));
    dirty();
  });
  document.addEventListener('pointermove', e => {
    const v = current();
    if (!v || locked) return;
    let hover = false;
    if (!e.target.matches('canvas') || draggingChat()) v.inventory_pointer(0,0,false);
    else {
      const {x,y} = position(e);
      v.inventory_pointer(x,y,true);
      hover = v.inventory_contains(x,y);
    }
    if (hover || hoveringInventory) dirty();
    hoveringInventory = hover;
  });
  document.addEventListener('pointerup', e => {
    if (locked) current()?.flush_camera_motion();
    if (panButton === e.button) {
      panButton = undefined;
      current()?.camera_pan_button(false);
      dirty();
    }
  });
  return {locked:()=>locked, cancel, update() {
    const p = locked ? current()?.inventory_cursor() : undefined;
    cursor.hidden = !p?.length;
    if (p?.length) {
      const {box,scale} = geometry(), area = stage.getBoundingClientRect();
      cursor.style.left = `${box.left-area.left+box.width/2+(p[0]-canvas.width/2)*scale}px`;
      cursor.style.top = `${box.top-area.top+box.height/2+(p[1]-canvas.height/2)*scale}px`;
    }
  }};
}
