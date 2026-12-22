// SPDX-License-Identifier: 0BSD
import {Program} from './scheduler.mjs';

// Selection and rendering are separate transactions. A candidate owns its
// staged recipe until it supplies a valid response for the current scene.
export function graphicsPrograms(host) {
  let candidate, active, stopped = false, change = 0, generation = 0;
  let lastFrame, awaiting = false;

  function invalidate() {
    generation++;
    lastFrame = undefined;
    host.redraw();
  }
  function cancelPreview() {
    change++;
    candidate?.close();
    candidate = undefined;
    host.viewer()?.discard_graphics();
    if (awaiting) host.status('');
    awaiting = false;
  }
  function stop() {
    cancelPreview();
    active?.close();
    active = undefined;
    stopped = false;
    invalidate();
    host.status('');
    host.programButton(false);
  }
  function failed(source, error) {
    source.close();
    if (source === candidate) {
      host.viewer()?.discard_graphics();
      candidate = undefined;
      awaiting = false;
      host.status(host.text('notice.program_refused',{error:error.message ?? error}));
      host.programButton(Boolean(active) || stopped);
    } else if (source === active) {
      active = undefined;
      stopped = true;
      invalidate();
      host.status(host.text('notice.program_stopped',{error:error.message ?? error}));
      host.hide();
    }
  }
  function frameKey(scene) {
    return [scene.replay, generation, scene.owner.position(), scene.width,
      scene.height, scene.backend, ...scene.owner.graphics_projection()].join(':');
  }
  function received(source, frame, words) {
    if (source !== candidate && source !== active) return;
    const scene = host.scene();
    if (!scene || scene.owner !== frame.owner || frameKey(scene) !== frame.identity) {
      if (scene && frame.key.generation === generation && frame.key.session === scene.replay) {
        source.missedSince ??= performance.now();
        if (performance.now() - source.missedSince > 1500)
          failed(source, Error(host.text('web.graphics_program_deadline')));
      } else {
        source.missedSince = undefined;
      }
      return;
    }
    source.missedSince = undefined;
    try {
      if (source === candidate) {
        scene.owner.prepare_contours(scene.width, scene.height, words);
        scene.owner.commit_graphics();
        active?.close();
        active = candidate;
        candidate = undefined;
        awaiting = stopped = false;
        host.selected(source.name);
        host.status('');
      }
      host.show();
      host.paint(performance.now(), words);
      lastFrame = {identity: frame.identity, words};
    } catch (error) {
      failed(source, error);
    }
  }
  return {
    invalidate, cancelPreview, stop,
    overrides: () => Boolean(active || candidate || awaiting || stopped),
    async preview(name, bytes, stage, valid) {
      cancelPreview();
      const request = change;
      const current = () => valid() && request === change;
      awaiting = true;
      host.status(host.text('notice.program_preview',{name}));
      host.programButton(true);
      try {
        if (!await stage(current) || !current()) return;
        const program = new Program({result: received, failure: failed});
        program.name = name;
        candidate = program;
        await program.load(bytes);
        if (!current()) { program.close(); return; }
        host.redraw();
      } catch (error) {
        if (!current()) return;
        if (candidate) failed(candidate, error);
        else {
          awaiting = false;
          host.viewer()?.discard_graphics();
          host.status(host.text('notice.program_refused',{error:error.message ?? error}));
          host.programButton(Boolean(active) || stopped);
        }
      }
    },
    paint(now) {
      if (!active && !stopped && host.viewer()?.graphics_name()) host.paint(now);
      if (!active && !candidate) return;
      const scene = host.scene();
      if (!scene) return;
      const identity = frameKey(scene);
      if (active && lastFrame?.identity === identity) host.paint(now, lastFrame.words);
      const poses = scene.owner.graphics_poses(scene.width, scene.height);
      const frame = {
        owner: scene.owner, identity, poses, key: {session: scene.replay, generation},
      };
      if (poses.length) candidate?.frame(frame);
      if (lastFrame?.identity !== identity) active?.frame(frame);
    },
  };
}
