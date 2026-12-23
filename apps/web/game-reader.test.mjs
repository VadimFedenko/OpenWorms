import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { frameSize, hudLimit } from './site/display.js';

globalThis.openWormsLocale = { text: key => key, detail: String };
const { gameReader, metadata, library } = await import('./site/library.js');

test('no bulk folder inputs in the viewer', async () => {
  const html = await readFile(new URL('./site/index.html', import.meta.url), 'utf8');
  assert.doesNotMatch(html, /webkitdirectory/i);
});

test('dropped Data folder only serves requested files in sequence', async () => {
  const log = [];
  const read = gameReader({
    name: 'DATA',
    getFile(path, options, ok, fail) {
      assert.equal(options.create, false);
      log.push(path);
      if (path === 'missing') return fail(new DOMException('', 'NotFoundError'));
      ok({ file: cb => cb({ size: 1, async arrayBuffer() {
        await new Promise(resolve => setImmediate(resolve));
        log.push('done');
        return Uint8Array.of(42).buffer;
      } }) });
    },
  });
  assert.deepEqual(log, []);
  for (const path of ['Data/../secret', 'Data//Gfx', 'User/Speech/a.wav', 'Data/C:/a', 'User/Games/a'])
    assert.equal(await read(path), null);
  const bytes = await Promise.all([read('Data\\Gfx\\Gfx.dir'), read('Data/missing'), read('Data/water/a.dir')]);
  assert.deepEqual(log, ['Gfx/Gfx.dir', 'done', 'missing', 'water/a.dir', 'done']);
  assert.deepEqual(bytes, [Uint8Array.of(42), null, Uint8Array.of(42)]);
});

test('native handles resolve exact components and recover after errors', async () => {
  const log = [];
  const root = {
    name: 'Worms Armageddon',
    async getDirectoryHandle(name) { log.push(name); return this; },
    async getFileHandle(name) {
      log.push(name);
      if (name === 'blocked') throw new DOMException('Denied', 'NotAllowedError');
      return { getFile: async () => new Blob(['a']) };
    },
  };
  const read = gameReader(root);
  await assert.rejects(read('Data/blocked'), { name: 'NotAllowedError' });
  assert.deepEqual(await read('User/Speech/Test/Hello.wav'), Uint8Array.of(97));
  assert.deepEqual(log, ['Data', 'blocked', 'User', 'Speech', 'Test', 'Hello.wav']);
});

test('library reads the WA signature in file order and the version in little endian', async () => {
  const demo = new Blob([await readFile(new URL('../../User/Games/demo.WAgame', import.meta.url))]);
  const result = await metadata(demo, (bytes, version, offset) => {
    assert.equal(version, 20);
    assert.ok(bytes.length > 0 && offset + bytes.length <= demo.size);
    return 'ok';
  });
  assert.equal(result, 'ok');
  await assert.rejects(metadata(new Blob(['AW', demo.slice(2)])), /web.library_prefix/);
});

test('render resolution follows the stage and respects the Wasm allocation budget', () => {
  assert.deepEqual(frameSize(1271, 711, 100), [1271, 711]);
  assert.deepEqual(frameSize(2560, 1440, 75), [1920, 1080]);
  assert.deepEqual(frameSize(7680, 4320, 100), [3840, 2160]);
  for (const [width, height] of [[10000, 700], [1000, 8000], [1, 1], [4000, 4000]]) {
    const [w, h] = frameSize(width, height, 100);
    assert.ok(w > 0 && h > 0 && w <= 4096 && h <= 4096 && w * h <= 3840 * 2160);
  }
});

test('the HUD slider accounts for inventory space when the window shrinks', () => {
  assert.equal(hudLimit(1440, 900), 200);
  assert.equal(hudLimit(480, 674), 100);
  assert.equal(hudLimit(1280, 405), 150);
});

test('folder drop survives reload with or without a persistent handle', async t => {
  globalThis.window = {};
  t.after(() => { delete globalThis.window; delete globalThis.document; });
  for (const native of [true, false]) {
    const settings = new Map(), files = new Map();
    const storage = {
      async get(key) { return settings.get(key); },
      async replace(handle, id, pending) {
        if (handle.getDirectoryHandle) settings.set('game',handle);
        settings.set('source',id);
        for (const [path,bytes] of pending) files.set(path,bytes);
      },
      async cache(id,path,bytes) { files.set(path,bytes); },
      async read(path) { return files.get(path); },
    };
    const blob = new Blob(['a']);
    const entry = {
      name:'Data', isDirectory:true,
      getFile(path,opts,ok) { ok({file:cb=>cb(blob)}); },
    };
    let permission = 'prompt', reads = 0;
    const handle = {
      name:'Data', kind:'directory',
      async queryPermission() { return permission; },
      async getDirectoryHandle() { return this; },
      async getFileHandle() { reads++; return {getFile:async()=>blob}; },
    };
    const elements = {};
    globalThis.document = {getElementById:id=>elements[id] ??= {}};
    let starts = 0, skips = 0;
    const launch = () => library(async read => (await read('Data/Gfx/archive'))[0] === 97,
      ()=>starts++, ()=>skips++, storage);
    const first = launch();
    const item = {webkitGetAsEntry:()=>entry};
    if (native) item.getAsFileSystemHandle = async()=>handle;
    await elements.gameSetup.ondrop({preventDefault(){},stopPropagation(){},dataTransfer:{items:[item]}});
    assert.equal(starts,1);
    assert.equal(settings.get('game'),native?handle:undefined);
    await first.resource('Data/Sound/example');
    let second = launch();
    assert.equal(await second.restoreGame(),true);
    assert.deepEqual(await second.resource('Data/Sound/example'),Uint8Array.of(97));
    assert.equal(reads,native?2:0);
    if (native) {
      permission = 'granted';
      second = launch();
      assert.equal(await second.restoreGame(),true);
      assert.equal(reads,3);
    }
    elements.gameSetup.showModal = elements.gameSetup.close = ()=>{};
    second.promptGame(false);
    elements.gameSkip.onclick();
    assert.equal(skips,0);
    second.promptGame(true);
    elements.gameSkip.onclick();
    assert.equal(skips,1);
  }
});
