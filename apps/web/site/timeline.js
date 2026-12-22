// SPDX-License-Identifier: 0BSD
const {text:t} = globalThis.openWormsLocale;

export function time(ticks) {
  const pad = n => String(Math.floor(n)).padStart(2,'0');
  return pad(ticks/3000)+':'+pad(ticks/50%60);
}

function counts(container, turn) {
  for (const [kind,count] of [['kill',turn.kills],['own',turn.own]]) {
    if (!count) continue;
    const part = document.createElement('span');
    part.className = kind;
    part.textContent = textCount(kind,count);
    container.append(part);
  }
}

function textCount(kind, count) {
  return t('web.timeline_count',{count,label:t(kind==='kill'?'toolbar.kill':'toolbar.self_kill')});
}
export function timeline(seek, jump) {
  const track = document.getElementById('segments');
  const events = document.getElementById('events');
  let turns = [], length = 1, through = 0, width = 0, scanning = true, last = 0, losses = 0;

  const rail = track.parentElement;
  const tip = document.createElement('div');
  tip.className = 'turn-tip';
  tip.hidden = true;
  const heading = document.createElement('strong');
  const details = document.createElement('div');
  tip.append(heading,details);
  rail.append(tip);
  let pointer, active, exact = false;
  const ranges = [];

  function highlight() {
    const x = pointer && pointer.x-track.getBoundingClientRect().left;
    const range = pointer && ranges.find(r=>r.left<=x && x<r.right);
    if (active !== range) {
      active?.span.classList.remove('hot');
      range?.span.classList.add('hot');
      active = range;
    }
    tip.hidden = !pointer;
    if (!pointer) return;
    const at = Math.round(length*Math.max(0,Math.min(1,x/Math.max(width,1))));
    heading.hidden = !range;
    heading.textContent = range?.turn.label ?? '';
    details.textContent = range ? range.elapsed : time(at);
    if (range) counts(details,range.turn);
    tip.style.left = Math.max(0,Math.min(width-tip.offsetWidth,x-tip.offsetWidth/2))+'px';
  }
  rail.addEventListener('pointermove', e => {
    if (e.pointerType==='touch') return;
    pointer = {x:e.clientX};
    highlight();
  });
  rail.addEventListener('pointerleave', () => {pointer=null;highlight();});

  function readTurns(viewer) {
    const rows = viewer.turn_rows();
    turns = [];
    for (let i=0;i<rows.length;i+=5) {
      const [at,color,label,kills,own] = rows.slice(i,i+5);
      turns.push({at:+at,color,label,kills:+kills,own:+own});
    }
  }

  function paint(viewer) {
    const focused = document.activeElement;
    const turnToFocus = events.contains(focused) ? focused.dataset.turnPosition : undefined;
    let replacement;
    ranges.length = 0;
    width = track.clientWidth;
    const px = at => Math.round(width*Math.min(at/length,1));
    const segments = document.createDocumentFragment(), labels = document.createDocumentFragment();
    for (const [i, turn] of turns.entries()) {
      const x = px(turn.at), size = px(turns[i+1]?.at ?? through)-x;
      if (size <= 0) continue;
      const span = document.createElement('i');
      span.style.backgroundColor = turn.color;
      span.style.left = x+'px';
      span.style.width = (size>2 ? size-1 : size)+'px';
      segments.append(span);

      const tag = document.createElement('button');
      const elapsed = time(turn.at).replace(/^0(?=\d:)/,'');
      ranges.push({left:x,right:x+size,turn,elapsed,span});
      const caption = t('web.timeline_caption',{turn:turn.label,time:elapsed});
      const summary = [['kill',turn.kills],['own',turn.own]]
        .filter(([,count])=>count).map(([kind,count])=>textCount(kind,count)).join(' · ');
      tag.setAttribute('aria-label',summary?t('web.timeline_summary',{caption,summary}):caption);
      tag.style.left = x+'px';
      tag.style.width = size+'px';
      tag.dataset.turnPosition = String(turn.at);
      if (tag.dataset.turnPosition === turnToFocus) replacement = tag;
      tag.onclick = () => jump(turn.at);
      labels.append(tag);
    }
    const positions = viewer?.marker_positions(width) ?? [];
    for (let i=0;i<positions.length;i+=2) {
      const pin = document.createElement('span');
      pin.className = positions[i+1] ? 'own' : 'kill';
      pin.style.left = (positions[i]-8)+'px';
      pin.setAttribute('aria-hidden','true');
      labels.append(pin);
    }
    track.replaceChildren(segments);
    events.replaceChildren(labels);
    replacement?.focus({preventScroll:true});
    highlight();
  }

  return {
    relabel(viewer) { if (viewer) { readTurns(viewer); paint(viewer); } },
    reset() {
      turns.length = losses = through = last = 0;
      scanning = true;
      exact = false;
      paint();
    },
    update(viewer, now) {
      if (scanning && !viewer.seeking()) {
        const deadline = performance.now()+2;
        do { scanning = viewer.scan_timeline(); } while (scanning && performance.now()<deadline);
      }
      if (exact===viewer.exact() && track.clientWidth===width && length===viewer.length() &&
          (through===viewer.indexed() || now-last<100 && scanning)) return;
      last = now;
      exact = viewer.exact();
      length = Math.max(1,viewer.length());
      through = viewer.indexed();
      if (viewer.turn_count()!==turns.length || losses!==viewer.loss_count()) {
        losses = viewer.loss_count();
        readTurns(viewer);
      }
      seek.max = length;
      document.getElementById('length').textContent = (viewer.exact()?'':'≈')+time(length);
      paint(viewer);
    }
  };
}
