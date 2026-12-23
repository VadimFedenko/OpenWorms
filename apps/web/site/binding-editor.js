// SPDX-License-Identifier: 0BSD
import {binding_slots, edited_bindings, input_hints} from './openworms_web.js';

const {text:t, detail, preferenceStatus} = globalThis.openWormsLocale;
const byId = id => document.getElementById(id);

function keycaps(keys) {
  const box = document.createElement('span');
  box.className = 'keycaps';
  for (const token of keys.split(/ (\+|\|) /)) {
    if (token === '+' || token === '|') box.append(token);
    else {
      const key = document.createElement('kbd');
      key.textContent = token;
      box.append(key);
    }
  }
  return box;
}

function hints(local) {
  const raw = input_hints(local), rows = [];
  for (let i=0; i<raw.length; i+=5) {
    const [group,id,keys,label,count] = raw.slice(i,i+5);
    rows.push({group,id,keys,label:t('web.help.'+id) || label,count:Number(count)});
  }
  return rows;
}

export function bindingEditor({current, releaseAll, apply}) {
  const list = byId('bindingHints'), dialog = byId('bindingDialog');
  const pad = byId('bindingPad'), error = byId('bindingError');
  const preview = byId('bindingPreview'), swap = byId('bindingSwap');
  let local = false, lastMode, expanded, capture, modifier, pending, zero = false;
  function cancel() {
    capture = modifier = pending = undefined;
    pad.hidden = byId('bindingReset').hidden = false;
    preview.hidden = swap.hidden = true;
    zero = false;
    dialog.close();
  }
  function commit({id,source}) {
    cancel();
    apply(source);
    list.querySelector('[data-action="'+id+'"] button')?.focus({preventScroll:true});
  }
  function change(id, index, keys = []) {
    try {
      const [source,...proposal] = edited_bindings(id,local,index,keys);
      if (!proposal.length) return commit({id,source});
      pending = {id,source};
      modifier = undefined;
      error.textContent = '';
      byId('bindingTitle').textContent = t('controls.swap_title');
      pad.hidden = byId('bindingReset').hidden = true;
      preview.hidden = swap.hidden = false;
      preview.replaceChildren();
      for (let i=0; i<2; ++i) {
        const name = document.createElement('div'), keys = document.createElement('div');
        name.textContent = proposal[i];
        keys.append(keycaps(proposal[2+i]), '→', keycaps(proposal[3-i]));
        preview.append(name,keys);
      }
      swap.focus();
    } catch (e) {
      modifier = undefined;
      if (dialog.open) error.textContent = detail(e);
      else preferenceStatus(detail(e));
    }
  }
  function begin(row,index) {
    releaseAll();
    capture = {id:row.id,index};
    error.textContent = '';
    byId('bindingTitle').textContent = (row.count>1 ? '#'+(index+1)+' · ' : '') + row.label;
    dialog.showModal();
  }
  swap.onclick = () => commit(pending);
  byId('bindingCancel').onclick = cancel;
  byId('bindingReset').onclick = () => change(capture.id,0);
  dialog.oncancel = e => { e.preventDefault(); cancel(); };
  window.addEventListener('blur', () => { if (capture) cancel(); });
  function accept(event,code) {
    const keys = [];
    if (event.shiftKey) keys.push('Shift');
    if (event.ctrlKey) keys.push('Control');
    if (event.altKey) keys.push('Alt');
    if (zero) keys.push('Digit0');
    keys.push(code);
    change(capture.id,capture.index,keys);
  }
  for (const type of ['keydown','keyup']) {
    document.addEventListener(type, e => {
      if (!capture) return;
      if (pending) {
        if (type === 'keydown' && e.repeat) {
          e.preventDefault();
          return;
        }
        // Native dialog buttons handle Enter, Tab and Escape.
        return;
      }
      e.stopImmediatePropagation();
      e.preventDefault();
      if (e.repeat || e.isComposing || e.metaKey || e.getModifierState('AltGraph')) return;
      if (type === 'keyup') {
        if (modifier?.code === e.code) accept(modifier,e.code);
        if (e.code === 'Digit0') zero = false;
      } else if (e.code === 'Escape' && !e.shiftKey) cancel();
      else if (/^(Shift|Control|Alt)(Left|Right)$|^Digit0$/.test(e.code)) {
        modifier = e;
        if (e.code === 'Digit0') zero = true;
      } else accept(e,e.code);
    },true);
  }
  pad.oncontextmenu = e => e.preventDefault();
  pad.onpointerdown = e => {
    if (!capture || e.pointerType === 'touch') return;
    const code = ['PointerLeft','PointerMiddle','PointerRight'][e.button];
    if (code) { e.preventDefault(); accept(e,code); }
  };
  pad.addEventListener('wheel',e => {
    e.preventDefault();
    if (capture && e.deltaY && !e.ctrlKey) accept(e,e.deltaY<0?'WheelUp':'WheelDown');
  },{passive:false});

  function button(row,keys,index) {
    const el = document.createElement('button');
    const title = document.createElement('span');
    title.textContent = index === undefined ? row.label : '#'+(index+1)+' · '+row.label;
    el.append(title,keycaps(keys));
    el.oncontextmenu = e => { e.preventDefault(); change(row.id,0); };
    if (row.count > 1 && index === undefined) {
      el.setAttribute('aria-expanded',String(expanded === row.id));
      el.onclick = () => {
        expanded = expanded === row.id ? undefined : row.id;
        render();
        list.querySelector('[data-action="'+row.id+'"] button').focus({preventScroll:true});
      };
    } else el.onclick = () => begin(row,index ?? 0);
    return el;
  }
  function render(rows = hints(local)) {
    byId('gameKeys').setAttribute('aria-pressed',String(local));
    byId('replayKeys').setAttribute('aria-pressed',String(!local));
    const fragment = new DocumentFragment();
    let group;
    for (const row of rows) {
      if (!row.label) continue;
      if (row.group !== group) {
        group = row.group;
        const heading = document.createElement('li');
        heading.className = 'binding-group';
        heading.textContent = t(group);
        fragment.append(heading);
      }
      const item = document.createElement('li');
      item.dataset.action = row.id;
      item.append(button(row,row.keys));
      if (expanded === row.id) {
        binding_slots(row.id,local).forEach((keys,i) => item.append(button(row,keys,i)));
      }
      fragment.append(item);
    }
    list.replaceChildren(fragment);
  }
  function tab(mode) {
    local = mode;
    expanded = undefined;
    byId('controlsPane').scrollTop = 0;
    render();
  }
  byId('gameKeys').onclick = () => tab(true);
  byId('replayKeys').onclick = () => tab(false);
  return function showHints() {
    const mode = !!current()?.local();
    if (mode !== lastMode) {
      if (capture) cancel();
      local = lastMode = mode;
      expanded = undefined;
    }
    const active = hints(mode);
    render(mode === local ? active : hints(local));
    for (const el of document.querySelectorAll('[data-command]')) {
      el.querySelector('.keycaps')?.remove();
      const row = active.find(row => row.id === el.dataset.command);
      if (row) el.append(keycaps(row.keys));
    }
    byId('playerUnlockKey').textContent = active.find(row => row.id === 'unlock_pointer')?.keys ?? '';
  };
}
