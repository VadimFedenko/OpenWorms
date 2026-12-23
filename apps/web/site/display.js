// SPDX-License-Identifier: 0BSD
// Match the frame allocation limits in apps/web/src/lib.rs.
export function frameSize(width, height, percent) {
  const ratio = Math.min(percent / 100, 4096 / width, 4096 / height,
    Math.sqrt((3840 * 2160) / (width * height)));
  return [Math.max(1, Math.floor(width * ratio)), Math.max(1, Math.floor(height * ratio))];
}

// Match the minimum logical inventory area in ow-themes/src/hud_scale.rs.
export function hudLimit(width, height) {
  return Math.max(5, Math.min(200, Math.floor(Math.min(width / 480, height / 270) * 20) * 5));
}

export function displaySettings(stage, resize, redraw) {
  const byId = id => document.getElementById(id);
  const resolution = byId('resolution'), hud = byId('hudScale'), detail = byId('detail');
  const saved = key => {
    try { return localStorage.getItem('openworms.' + key); } catch { return null; }
  };
  function restore(control) {
    const value = saved(control.id);
    if (value !== null && [...control.options].some(option => option.value === value))
      control.value = value;
  }
  restore(resolution);
  const percent = Number(saved(hud.id));
  let preferred = percent >= 5 && percent <= 200 ? percent : 100;

  let width, height;
  let previous;
  const preferenceKey = 'view.v1';
  function apply(viewer) {
    const w = stage.clientWidth, h = stage.clientHeight;
    if (!w || !h) return;
    const [nextW, nextH] = frameSize(w, h, Number(resolution.value));
    if (nextW !== width || nextH !== height) {
      width = nextW;
      height = nextH;
      resize(width, height);
      byId('dimensions').textContent = width + ' × ' + height;
    }
    const limit = hudLimit(w, h);
    hud.min = String(Math.min(75, Math.max(5, limit - 25)));
    hud.max = String(limit);
    hud.value = String(Math.min(preferred, limit));
    byId('hudValue').textContent = hud.value + '%';
    if (!viewer) return;
    // Keep the apparent HUD size stable when lowering render resolution.
    viewer.set_hud_percent(Math.round(Number(hud.value) * width / w));
    viewer.resize_viewport(width, height);
    redraw();
  }
  let current;
  function refresh() { apply(current()); }
  function save(event) {
    try { localStorage.setItem('openworms.' + event.target.id, event.target.value); } catch {}
  }
  return {
    start(getViewer) {
      current = getViewer;
      new ResizeObserver(refresh).observe(stage);
      resolution.onchange = event => { save(event); refresh(); };
      hud.oninput = () => { preferred = Number(hud.value); refresh(); };
      hud.onchange = save;
      detail.onchange = event => {
        save(event);
        current()?.set_detail(Number(detail.value));
        redraw();
      };
      refresh();
    },
    remember(viewer) {
      const value = JSON.stringify(Array.from(viewer.view_preferences()));
      if (previous === value) return;
      previous = value;
      try { localStorage.setItem('openworms.' + preferenceKey, value); } catch {}
    },
    attach(viewer) {
      previous = saved(preferenceKey);
      try {
        const values = JSON.parse(previous);
        if (Array.isArray(values) && values.length === 13 && values.every(Number.isInteger))
          viewer.restore_view_preferences(Int32Array.from(values));
      } catch {}
      detail.value = String(viewer.detail());
      restore(detail);
      viewer.set_detail(Number(detail.value));
      apply(viewer);
    },
  };
}
