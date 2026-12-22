import { strict as assert } from 'node:assert';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';

globalThis.openWormsLocale = { text: key => key, detail: String };
const { gameReader } = await import('./site/library.js');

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
