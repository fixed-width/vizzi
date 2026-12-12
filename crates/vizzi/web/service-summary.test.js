import {test} from 'node:test';
import assert from 'node:assert/strict';
import {summarise, visibleMap} from './service-summary.js';

function pair(from, to, ...kinds) {
  return {from, to, id:JSON.stringify([from,to]), links:kinds.map(kind => ({from,to,kind}))};
}

test('one shared endpoint summarises its neighbours once per direction and relationship', () => {
  const a = pair('a','hub','topic','topic','selector');
  const b = pair('b','hub','topic');
  const back = pair('hub','a','topic');
  const loop = pair('hub','hub','topic');
  const result = summarise(['a','b','hub','loose'], [a,b,back,loop]);
  assert.deepEqual(result.isolated, ['loose']);
  assert.equal(result.rows.length, 1);
  const [row] = result.rows;
  assert.equal(row.id, 'hub');
  const members = (direction,kind) => row.groups.find(g => g.direction === direction && g.kind === kind).pairs;
  assert.deepEqual(members('incoming','topic'), [a,b]);
  assert.deepEqual(members('incoming','selector'), [a]);
  assert.deepEqual(members('outgoing','topic'), [back]);
  assert.deepEqual(members('self','topic'), [loop]);
});

test('a focus with no matching pairs has its own first row, even if other branches still connect', () => {
  const link = pair('api','worker','address');
  const {rows, isolated} = summarise(['api','worker','queue','unused'], [link], 'queue');
  assert.deepEqual(rows[0], {id:'queue', groups:[]});
  assert.equal(rows.length, 2);
  assert.deepEqual(isolated, ['unused']);
  assert.deepEqual(summarise(['queue'], [], 'queue'), {rows:[{id:'queue', groups:[]}], isolated:[]});
});

test('both busy participants show their complete neighbourhood including links between them', () => {
  const ids = ['sales/Pod/x', 'other/Pod/x', '__proto__', 'b', 'c'];
  const links = [[0,1],[0,2],[0,3],[1,0],[2,1],[4,1]].map(([a,b]) => pair(ids[a], ids[b], 'custom'));
  const {rows} = summarise(ids,links);
  assert.deepEqual(rows.map(row => row.id), ids.slice(0,2));
  for (const row of rows) {
    const represented = row.groups.flatMap(g => g.pairs);
    const actual = links.filter(pair => pair.to === row.id || pair.from === row.id);
    assert.deepEqual(represented.map(p => p.id).sort(), actual.map(p => p.id).sort());
  }
  const focused = summarise(ids, links, 'c');
  assert.equal(focused.rows[0].id, 'c');
  assert.deepEqual(focused.rows[0].groups[0].pairs, [links.at(-1)]);
});

test('hidden totals count pairs once across endpoints and repeated or mixed references', () => {
  const ids = ['a','b','c','d'];
  const links = [pair('a','b','addr','addr','startup'), pair('b','a','addr'),
    pair('c','b','startup'),pair('d','c','addr')].flatMap(p => p.links);
  const hidden = visibleMap(ids, links, new Set(['a','b']));
  assert.deepEqual(hidden.ids, ['c','d']);
  assert.deepEqual(hidden.links, [links.at(-1)]);
  assert.equal(hidden.hiddenPairs, 3);
  assert.equal(visibleMap(ids, links, new Set(ids)).hiddenPairs, 4);
  assert.deepEqual(visibleMap(ids, links, new Set()), {ids,links,hiddenPairs:0});
});
