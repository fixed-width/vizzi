import { test } from 'node:test';
import assert from 'node:assert/strict';
import { branchConnections, neighbourhood, overviewLayout } from './service-overview.js';

test('expansion follows direction and only marks visible neighbours with another step', () => {
  const edges = [
    {from:'start',to:'api'}, {from:'api',to:'worker'}, {from:'worker',to:'end'},
    {from:'external',to:'start'}, {from:'other',to:'island'},
  ];
  const open = new Set(['api']);
  assert.deepEqual(branchConnections(edges, open, 'in'), {visible:[edges[0]], more:new Set(['start'])});
  assert.deepEqual(branchConnections(edges, open, 'out'), {visible:[edges[1]], more:new Set(['worker'])});
  assert.deepEqual(branchConnections(edges, open, 'both'),
    {visible:edges.slice(0,2), more:new Set(['start','worker'])});
  open.add('worker');
  assert.deepEqual(branchConnections(edges, open, 'both'),
    {visible:edges.slice(0,3), more:new Set(['start'])});
  open.add('start');
  assert.deepEqual(branchConnections(edges, open, 'both'),
    {visible:edges.slice(0,4), more:new Set()});
});

test('fit includes open nodes, loops and shortcuts without moving landmarks or fitting disconnected groups', () => {
  const ids = ['start','next','end', ...Array.from({length:40}, (_, i) => 'other'+i)];
  const edges = [['start','next'],['next','end'],['start','end'],['next','next']]
    .map(([from, to], id) => ({from,to,id}));
  const map = overviewLayout(ids, edges, 334, 176);
  const first = neighbourhood(map, edges.slice(0,1), new Set(['start']), 176);
  assert.deepEqual([...first.points.keys()].sort(), ['next','start']);
  const {points, bounds} = neighbourhood(map, edges, new Set(['start','next']), 176);
  assert.equal(points.size, 3);
  assert.deepEqual(points.get('next'), first.points.get('next'));
  assert.ok(bounds.height < map.height && bounds.width > first.bounds.width);
  for (const {x,y} of points.values()) {
    assert.ok(bounds.x - bounds.width/2 < x && bounds.x + bounds.width/2 > x+176);
    assert.ok(bounds.y - bounds.height/2 < y-30 && bounds.y + bounds.height/2 > y+30);
  }
  for (const {y} of map.routes.values()) assert.ok(Math.abs(y-bounds.y) + 14 < bounds.height/2);
  const empty = neighbourhood(map, [], new Set(['next']), 176);
  assert.deepEqual([...empty.points.keys()], ['next']);
  assert.equal(empty.bounds.x, points.get('next').x+88);
  assert.equal(empty.bounds.y, points.get('next').y);
  assert.equal(empty.bounds.width, 176 + 40, 'leave 20px clearance on each side of a lone node');
  assert.equal(empty.bounds.height, 60 + 40);
  const incoming = neighbourhood(map, edges.slice(1,2), new Set(['end']), 176);
  assert.ok(incoming.points.has('next'), 'incoming references reveal the source');
});

test('fit includes the outermost labels on a dense set of incoming links', () => {
  const ids = ['a','b','c','d','e','f','g','h'];
  const edges = ids.slice(0,4).flatMap(from => ids.slice(4).map(to => ({id:from+to,from,to})));
  const map = overviewLayout(ids, edges, 334, 176);
  const {bounds} = neighbourhood(map, edges, new Set(ids.slice(4)), 176);
  assert.equal(bounds.height, map.height);
  assert.equal(bounds.y, map.height / 2);
});

// Inspect the control polygon of the SVG path. Curves must progress towards
// their destination without doubling back behind an adjacent service.
function pathPoints(d) {
  const points = [];
  let x, y;
  for (const [, op, args] of d.matchAll(/([MChHV])([^MChHV]+)/g)) {
    const numbers = args.trim().split(/\s+/).map(Number);
    if (op === 'h') x += numbers[0];
    else if (op === 'H') x = numbers[0];
    else if (op === 'V') y = numbers[0];
    else {
      for (let i = 0; i < numbers.length; i += 2) {
        x = numbers[i];
        y = numbers[i + 1];
        points.push({x, y});
      }
      continue;
    }
    points.push({x, y});
  }
  return points;
}

function diagram(nodes, pairs) {
  const links = pairs.map(([from, to]) => ({from, to, id: JSON.stringify([from, to])}));
  const layout = overviewLayout(nodes, links, 334, 176);
  const {points, routes, width, height} = layout;
  assert.deepEqual([...points.keys()].sort(), [...nodes].sort());
  assert.equal(routes.size, links.length);
  const boxes = [];
  function inside(x, y, w, h) {
    assert.ok(x >= 0 && y >= 0 && x + w <= width && y + h <= height, 'inside diagram');
    for (const box of boxes) {
      assert.ok(x + w <= box.x || x >= box.right || y + h <= box.y || y >= box.bottom,
        'node and connection controls must not overlap');
    }
    boxes.push({x, y, right:x+w, bottom:y+h});
  }
  for (const [key, {x, y, id}] of points) {
    assert.equal(key, id);
    inside(x, y - 30, 176, 60);
  }
  for (const {id, from, to} of links) {
    const {x, y, tip, d} = routes.get(id);
    inside(x - 56, y - 14, 112, 28);
    const path = pathPoints(d);
    assert.deepEqual(path.at(-1), {x:tip.x, y:tip.y});
    assert.ok(path.some(p => p.x === x && p.y === y) ||
      path.some((p, i) => i && p.y === y && path[i-1].y === y && (p.x-x)*(path[i-1].x-x) < 0),
      'the label sits on its own connector');
    const target = points.get(to);
    assert.ok(tip.x >= target.x && tip.x <= target.x + 176 && Math.abs(tip.y - target.y) <= 30,
      'the arrowhead touches its own destination');
    const source = points.get(from);
    assert.equal(tip.angle, from === to ? 90 : source.x < target.x ? 0 : 180);
    if (from === to) {
      assert.equal(tip.y, source.y - 30);
      assert.ok(y < tip.y && path[0].x < x && x < tip.x);
      for (const other of points.values()) {
        if (other.x === source.x && other.y < source.y) assert.ok(y > other.y + 30);
      }
    } else {
      const right = target.x > source.x;
      if (Math.abs(source.x - target.x) > 334) {
        assert.ok(Math.abs(source.x + 88 - x) >= 334 && Math.abs(target.x + 88 - x) >= 334,
          'a shortcut label must leave both endpoint gaps free');
      }
      assert.equal(path[0].x, right ? source.x + 176 : source.x);
      assert.ok(Math.abs(path[0].y - source.y) <= 30);
      assert.equal(tip.x, right ? target.x : target.x + 176);
      for (let i = 1; i < path.length; i++) {
        assert.ok(right ? path[i].x >= path[i-1].x : path[i].x <= path[i-1].x);
      }
    }
  }
  return layout;
}

test('a cycle, shortcut, reverse link, self-reference and disconnected nodes share one map', () => {
  const ids = ['a', 'b', 'c', 'd', 'default/Pod/b', '__proto__', 'isolated'];
  const links = [['a','b'], ['b','a'], ['b','c'], ['c','d'], ['d','a'], ['a','c'], ['c','c'],
    ['default/Pod/b','__proto__']];
  assert.deepEqual(diagram(ids, links), diagram(ids, links));
});

test('converging arrows have separate tips and a chain reads left to right', () => {
  const ids = ['d', 'c', 'b', 'a'];
  const {points, routes} = diagram(ids, [['a','b'], ['b','c'], ['c','d'], ['a','d'], ['b','d']]);
  for (const [a,b] of [['a','b'], ['b','c'], ['c','d']]) assert.ok(points.get(a).x < points.get(b).x);
  const tips = ['a','b','c'].map(from => routes.get(JSON.stringify([from,'d'])).tip.y);
  tips.sort((a, b) => a - b);
  assert.ok(tips[1] - tips[0] > 10 && tips[2] - tips[1] > 10, 'clear the height of each arrowhead');
});

test('crowded pointer strips follow the straight segments and meet without overlapping', () => {
  const workers = Array.from({length: 8}, (_, i) => 'worker' + i);
  for (const outgoing of [false, true]) {
    const links = workers.map(id => outgoing ? ['hub', id] : [id, 'hub']);
    const {routes} = diagram(['hub', ...workers], links);
    const strips = [];
    for (const {d, ports} of routes.values()) {
      const path = pathPoints(d);
      const shared = ports.filter(port => port.spacing !== undefined);
      assert.equal(shared.length, 1, 'the isolated end keeps the full hit area');
      const strip = shared[0];
      assert.ok(strip.spacing > 0);
      const segment = outgoing ? path.slice(0, 2) : path.slice(-2).reverse();
      assert.deepEqual(segment, [{x: strip.x, y: strip.y}, {x: strip.x + strip.length, y: strip.y}]);
      strips.push(strip);
    }
    strips.sort((a, b) => a.y - b.y);
    for (let i = 1; i < strips.length; i++) {
      const upper = strips[i-1], lower = strips[i];
      assert.ok(Math.abs(upper.y + upper.spacing / 2 - (lower.y - lower.spacing / 2)) < 1e-6);
    }
  }
});

test('a loop at an entry point cannot turn its downstream chain backwards', () => {
  const {points, routes} = diagram(['branch', 'entry', 'b', 'a', 'c'], [
    ['entry','entry'], ['entry','branch'], ['branch','a'], ['branch','b'], ['branch','c'],
  ]);
  assert.ok(points.get('entry').x < points.get('branch').x);
  const link = routes.get(JSON.stringify(['entry','branch']));
  assert.equal(pathPoints(link.d)[0].y, points.get('entry').y, 'the loop uses the top of the node');
});

test('a cycle starts at the busiest source, with inventory order breaking ties', () => {
  const cycle = [['a','b'], ['b','a']];
  const {points} = diagram(['a','b'], cycle);
  assert.ok(points.get('a').x < points.get('b').x);
  const branch = diagram(['b','a','c'], [...cycle, ['a','c']]);
  assert.ok(branch.points.get('a').x < branch.points.get('b').x);
});

test('single links line up and a reverse arrow uses the appropriate side of a junction', () => {
  const line = diagram(['a','b'], [['a','b']]);
  assert.equal(line.routes.values().next().value.y, line.points.get('a').y);
  const {points, routes} = diagram(['a','b','c'], [['a','a'],['a','b'],['b','a'],['b','c']]);
  const exit = routes.get(JSON.stringify(['b','c']));
  assert.equal(pathPoints(exit.d)[0].y, points.get('b').y);
  assert.equal(exit.y, exit.tip.y);
  assert.equal(exit.y, points.get('c').y);
});

test('all nodes survive a filter with no matching edges', () => {
  const one = diagram(['one'], []);
  assert.ok(one.width < 2 * 176 && one.height < 3 * 60);
  assert.equal(one.points.get('one').x + 88, one.width / 2);
  const many = diagram(Array.from({length: 32}, (_, i) => String(i)), []);
  assert.ok(many.width < 1024 && many.height < 1024);
});

test('a dense set of connections has space for every keyboard target', () => {
  const callers = ['w', 'x', 'y', 'z'], servers = ['a', 'b', 'c', 'd'];
  const {routes, height, points} = diagram([...callers, ...servers],
    callers.flatMap((id, i) => (i % 2 ? servers : servers.toReversed()).map(target => [id, target])));
  for (const {y} of routes.values()) assert.ok(y >= 20 && y <= height - 20);
  const rows = [...routes.values()].map(route => route.y);
  assert.equal(Math.min(...rows), height - Math.max(...rows), 'centre the dense column of labels');
  for (const from of callers) {
    const labels = servers.map(to => routes.get(JSON.stringify([from, to])).y);
    assert.deepEqual(labels, labels.toSorted((a, b) => a - b), 'fan out in target order');
    assert.equal((labels[0] + labels.at(-1)) / 2, points.get(from).y, 'keep each caller’s labels together');
  }
});

test('a shortcut never runs through the label of another connection', () => {
  const {routes} = diagram(['start', 'upper', 'middle', 'lower', 'end'], [
    ['start','upper'], ['start','middle'], ['start','lower'], ['upper','end'], ['start','end'],
  ]);
  const shortcut = routes.get(JSON.stringify(['start', 'end']));
  for (const link of routes.values()) {
    if (link !== shortcut) assert.ok(Math.abs(link.y - shortcut.y) >= 16);
  }
});

test('a self-loop stays between its node and the shortcut label in either input order', () => {
  const paths = [['a','b'], ['b','c'], ['b','b'], ['a','c']];
  for (const edges of [paths, paths.toReversed()]) {
    const {routes} = diagram(['a','b','c'], edges);
    const loop = routes.get(JSON.stringify(['b','b']));
    const shortcut = routes.get(JSON.stringify(['a','c']));
    assert.ok(loop.y > shortcut.y + 28, 'loop stems clear the shortcut label');
  }
});

test('a fan of arrows leaves the source in destination order', () => {
  const outgoing = ['a','b','c'].map(id => ['gateway',id]);
  const {routes,points} = diagram(['gateway','c','b','a','standalone'], outgoing);
  const fan = outgoing.map(pair => routes.get(JSON.stringify(pair)))
    .sort((a, b) => a.tip.y - b.tip.y);
  assert.ok(fan[0].y < fan[1].y && fan[1].y < fan[2].y);
  const starts = fan.map(connector => pathPoints(connector.d)[0].y);
  assert.ok(starts[0] < starts[1] && starts[1] < starts[2]);
  assert.equal(starts[1], points.get('gateway').y);
  assert.equal(fan[1].y, starts[1]);
  for (const {y,tip} of fan) assert.equal(y,tip.y, 'single address aligns with its destination');
  const reverse = diagram(['gateway','c','b','a'], outgoing.map(([from,to]) => [to,from]));
  for (const {y,d} of reverse.routes.values()) assert.equal(y, pathPoints(d)[0].y, 'single outgoing link aligns with its source');
});

test('separate cycles fit beside each other without forming a long chain', () => {
  const ids = ['a', 'b', 'c', 'd', 'e'];
  const {width} = diagram(ids, [['a','b'],['b','a'],['c','d'],['d','c'],['e','e']]);
  assert.ok(width < 2 * 334, 'two columns suffice for these independent cycles');
  diagram(['a','b'], [['a','a'],['b','b']]);
});

test('opposite directions and many incoming connections retain distinct controls', () => {
  const workers = Array.from({length: 100}, (_, i) => 'worker' + i);
  diagram([...workers, 'collector', 'standalone'], workers.flatMap(id =>
    [[id, 'collector'], ['collector', id]]));
});
