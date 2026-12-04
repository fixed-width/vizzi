import assert from 'node:assert/strict';
import {test} from 'node:test';
import {installCSharpProjectLoading} from './csharp-project-loading.js';

function fixture(read = async () => 'undecided') {
  const dialog = new class extends EventTarget {
    open = false;
    showModal() { this.open = true; }
    close(value = '') {
      this.returnValue = value;
      this.open = false;
      this.dispatchEvent(new Event('close'));
    }
  }();
  const saved = [], menu = {closest: () => ({})};
  const approve = installCSharpProjectLoading(dialog, menu, {
    read, save: async allow => { saved.push(allow); return 'trusted'; }, failed: assert.fail,
  });
  const lookup = signal => approve({language: 'csharp'}, signal);
  return {dialog, menu, lookup, saved};
}

const nextTurn = () => new Promise(resolve => setImmediate(resolve));

test('cancelling a lookup during the permission read never opens its dialog', async () => {
  let release, initial = true;
  const {dialog, lookup, saved} = fixture(() => {
    if (initial) { initial = false; return Promise.resolve('undecided'); }
    return new Promise(resolve => { release = resolve; });
  });
  const controller = new AbortController();
  const result = assert.rejects(lookup(controller.signal), {name: 'AbortError'});
  await nextTurn();
  controller.abort();
  release('undecided');
  await nextTurn();
  assert.equal(dialog.open, false);
  await result;
  assert.deepEqual(saved, []);
});

test('cancelling the last lookup closes its visible dialog without saving', async () => {
  const {dialog, lookup, saved} = fixture();
  const controller = new AbortController();
  const result = assert.rejects(lookup(controller.signal), {name: 'AbortError'});
  await nextTurn();
  assert.equal(dialog.open, true);
  controller.abort();
  assert.equal(dialog.open, false);
  await result;
  assert.deepEqual(saved, []);
});

test('a dialog explicitly requested from the menu survives lookup cancellation', async () => {
  const {dialog, menu, lookup, saved} = fixture();
  const controller = new AbortController();
  const result = assert.rejects(lookup(controller.signal), {name: 'AbortError'});
  await nextTurn();
  menu.onclick();
  controller.abort();
  assert.equal(dialog.open, true);
  dialog.close('allow');
  await result;
  assert.deepEqual(saved, [true]);
});
