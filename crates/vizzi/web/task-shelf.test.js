import {test} from 'node:test';
import assert from 'node:assert/strict';
import {TaskWorkspace} from './task-workspace.js';
import {TaskShelf} from './task-shelf.js';
import {installTaskControls} from './workspace-tasks.js';
const token=n=>n.toString(16).padStart(64,'0');
const layout=()=>new TaskWorkspace(token(1)).serialize();
function controlsDocument(){
 const elements=new Map();
 const createElement=()=>({
  children:[],dataset:{},showModal(){},close(){},
  setAttribute(name,value){this[name]=value;},
  append(...nodes){this.children.push(...nodes);},
  replaceChildren(){this.children=[];},
 });
 return {createElement,getElementById(id){
  if(!elements.has(id))elements.set(id,createElement());
  return elements.get(id);
 },querySelectorAll(){return [];}};
}
test('editing the active task preserves the other task and deleting it preserves the active task',()=>{
 const first=new TaskWorkspace(token(1));first.openRoot({id:token(2),name:'first',kind:'function',parents:[],source:{file:token(90),version:token(91),context:token(92),path:'lib.rs',line:1,end_line:2}},'lib.rs');
 const shelf=new TaskShelf(layout()),a=shelf.active,b=shelf.create(first.serialize(),'  Second  ');
 assert.equal(shelf.current().title,'Second');
 const revised=new TaskWorkspace(token(42)).serialize();
 shelf.open(a);shelf.update(revised);shelf.rename(a,'  First  ');
 assert.equal(shelf.tasks.find(t=>t.id===b).title,'Second');
 assert.equal(shelf.tasks.find(t=>t.id===b).layout,first.serialize());
 assert.equal(shelf.current().title,'First');
 assert.equal(shelf.current().layout,revised);
 shelf.remove(b);assert.equal(shelf.current().id,a);assert.equal(shelf.tasks.length,1);
 for(const operation of [()=>new TaskShelf('{}'),()=>shelf.create('{}'),()=>shelf.rename(a,'  '),()=>shelf.create(layout(),'  ')])assert.throws(operation);
});
test('tasks keep independent layouts and names across switching, reload and deletion',()=>{
 const shelf=new TaskShelf(layout()),first=shelf.active;shelf.rename(first,'Trace input');const second=shelf.create(layout(),'Investigate output');assert.notEqual(first,second);assert.equal(shelf.current().title,'Investigate output');shelf.open(first);assert.equal(shelf.current().title,'Trace input');const restored=TaskShelf.restore(shelf.serialize());assert.equal(restored.active,first);assert.equal(restored.tasks.length,2);restored.remove(second);assert.equal(restored.tasks.length,1);assert.throws(()=>restored.remove(first));
});
test('task storage rejects invalid layouts and changes atomically at its bounds',()=>{
 const shelf=new TaskShelf(layout()),before=shelf.serialize();assert.throws(()=>shelf.update('invalid'));assert.equal(shelf.serialize(),before);assert.throws(()=>shelf.rename(shelf.active,''));assert.equal(shelf.serialize(),before);for(let n=1;n<12;n++)shelf.create(layout(),'Task '+n);const full=shelf.serialize();assert.throws(()=>shelf.create(layout(),'Extra'));assert.equal(shelf.serialize(),full);assert.throws(()=>TaskShelf.restore('{"schema":1,"tasks":[]}'));
});
test('forks preserve archived tasks while isolating current edits and rejecting corrupt persisted data',()=>{
 const shelf=new TaskShelf(layout()),fork=shelf.fork();fork.rename(fork.active,'Different');assert.equal(shelf.current().title,'Untitled task');assert.equal(fork.current().title,'Different');const saved=JSON.parse(shelf.serialize());for(const change of [d=>d.active='missing',d=>d.tasks[0].layout='{}',d=>d.tasks[0].title='',d=>d.tasks[0].updated=-1,d=>d.tasks.push(d.tasks[0]),d=>d.next=1]){const bad=structuredClone(saved);change(bad);assert.throws(()=>TaskShelf.restore(JSON.stringify(bad)));}
});
test('task renaming, updates and persistence validate their public byte and identity bounds',()=>{
 const shelf=new TaskShelf(layout());shelf.rename(shelf.active,'é'.repeat(128));assert.equal(shelf.current().title,'é'.repeat(128));assert.equal(TaskShelf.restore(shelf.serialize()).current().title,shelf.current().title);assert.throws(()=>shelf.rename(shelf.active,'é'.repeat(129)));assert.throws(()=>shelf.open('missing'));assert.throws(()=>shelf.remove('missing'));assert.throws(()=>shelf.rename('missing','Name'));assert.throws(()=>shelf.create(layout(),''));assert.throws(()=>shelf.update(null));shelf.update(layout());assert.equal(shelf.current().layout,layout());
 const saved=JSON.parse(shelf.serialize());for(const change of [d=>d.schema=2,d=>d.next=1e6+1,d=>d.next=2.5,d=>d.tasks[0].id='t0',d=>d.tasks[0].id='t2',d=>d.tasks[0].updated=1.2,d=>d.tasks[0].title=null,d=>d.tasks[0]=null,d=>d.tasks=null]){const bad=structuredClone(saved);change(bad);assert.throws(()=>TaskShelf.restore(JSON.stringify(bad)));}
 assert.throws(()=>TaskShelf.restore(' '.repeat(3*1024*1024+1)));const before=shelf.serialize();assert.throws(()=>shelf.commit(Array(20).fill({layout:'x'.repeat(200000)})));assert.equal(shelf.serialize(),before);
});
test('clear task discards a live layout that cannot be serialized',()=>{
 const shelf=new TaskShelf(layout()),active=shelf.active;shelf.rename(active,'Large investigation');const other=shelf.create(layout(),'Other task');shelf.open(active);
 const key='vizzi.visual.tasks.v1.source',values=new Map([[key,shelf.serialize()]]),storage={getItem:name=>values.get(name)??null,setItem:(name,value)=>values.set(name,value)},document=controlsDocument();let replacement=null;const failures=[];
 const controls=installTaskControls({read:()=>({serialize(){throw new Error('Task layout exceeds its storage allowance');}}),replace:model=>replacement=model,snapshot:()=>token(1),changed:()=>{},failed:error=>failures.push(error),storage,document});controls.load('source',token(1));
 document.getElementById('clear-task').onclick();
 assert.deepEqual(failures,[]);assert.equal(replacement.items().length,0);const stored=TaskShelf.restore(values.get(key));assert.equal(stored.current().title,'Large investigation');assert.equal(stored.tasks.find(task=>task.id===other).title,'Other task');
});

function twoReaders() {
 const key='vizzi.visual.tasks.v1.source', values=new Map(), failures=[];
 const storage={getItem:key=>values.get(key)??null,setItem:(key,value)=>values.set(key,value)};
 function reader(){
  let current;
  const document=controlsDocument();
  const controls=installTaskControls({read:()=>current,replace:model=>current=model,snapshot:()=>token(1),changed:()=>{},failed:e=>failures.push(e.message),storage,document});
  current=controls.load('source',token(1));
  return {save:controls.save,document,
   create:()=>document.getElementById('new-workspace').onclick(),
   rows(){
    document.getElementById('show-task-shelf').onclick();
    return document.getElementById('task-list').children;
   },
   edit(n){
   current.openRoot({id:token(n),name:'fn'+n,kind:'function',parents:[],source:{file:token(90),version:token(91),context:token(92),path:'lib.rs',line:n,end_line:n+1}},'lib.rs');
   controls.save();
  }};
 }
 const stored=()=>TaskShelf.restore(values.get(key));
 return {reader,failures,stored,remove(id){
  const next=stored();
  next.remove(id);
  storage.setItem(key,next.serialize());
 }};
}

test('an unchanged tab cannot overwrite a newer task, and divergent edits remain recoverable',()=>{
 const {reader,stored}=twoReaders();
 const a=reader();a.edit(2);
 const b=reader();b.edit(3);
 a.save();
 assert.equal(JSON.parse(stored().current().layout).views.length,2);
 a.edit(4);
 b.save();
 a.save();
 const tasks=stored().tasks;
 assert.equal(tasks.length,2);
 assert.deepEqual(tasks.map(t=>JSON.parse(t.layout).views.map(v=>v.symbol.name)),[['fn2','fn3'],['fn2','fn4']]);
 assert.match(tasks[1].title,/Recovered/);
});

test('edits to different tasks retain both tasks',()=>{
 const {reader,stored}=twoReaders();
 const a=reader();a.edit(2);
 const b=reader();b.document.getElementById('new-workspace').onclick();b.edit(3);
 a.edit(4);
 assert.equal(stored().tasks.length,2);
 b.edit(5);
 assert.deepEqual(stored().tasks.map(t=>JSON.parse(t.layout).views.length),[2,2]);
});

test('deleting an open task in another tab never lets an old layout revive that identity',()=>{
 const {reader,stored,remove}=twoReaders();
 const a=reader();a.edit(2);
 const b=reader();b.document.getElementById('new-workspace').onclick();
 const original=stored().tasks[0].id;
 assert.notEqual(stored().active,original);
 remove(original);
 a.save();
 assert.equal(stored().tasks.length,1);
 a.edit(3);
 assert.ok(stored().tasks.every(t=>t.id!==original));
 assert.match(stored().current().title,/Recovered/);
 assert.deepEqual(JSON.parse(stored().current().layout).views.map(v=>v.symbol.name),['fn2','fn3']);
});

test('creating a task in an untouched tab preserves the newer layout without a recovery',()=>{
 const {reader,stored}=twoReaders();
 const a=reader();a.edit(2);
 const b=reader();b.edit(3);
 a.create();
 const tasks=stored().tasks;
 assert.equal(tasks.length,2);
 assert.deepEqual(tasks.map(t=>JSON.parse(t.layout).views.length),[2,0]);
});

test('switching away from an unchanged task deleted elsewhere does not recreate it',()=>{
 const {reader,stored,remove}=twoReaders();
 const a=reader();a.edit(2);a.create();
 const b=reader(),[original]=a.rows();
 b.rows()[0].children[0].onclick();
 remove('t2');
 original.children[0].onclick();
 assert.deepEqual(stored().tasks.map(t=>t.id),['t1']);
});

test('deleting a different task frees a slot for a divergent unsaved layout',()=>{
 const {reader,stored,failures}=twoReaders();
 const a=reader();a.edit(2);
 for(let i=1;i<12;i++)a.create();
 const b=reader();b.edit(3);
 a.edit(4);
 assert.match(failures.at(-1),/full/);
 const first=a.rows()[0];
 first.children.find(node=>node.textContent==='Delete').onclick();
 const shelf=stored();
 assert.equal(shelf.tasks.length,12);
 assert.ok(shelf.tasks.every(t=>t.id!=='t1'));
 assert.match(shelf.current().title,/Recovered/);
 assert.deepEqual(shelf.tasks.slice(-2).map(task=>JSON.parse(task.layout).views[0].symbol.name),['fn3','fn4']);
});

test('an untouched new tab does not recover the empty layout when another tab saved first',()=>{
 const {reader,stored}=twoReaders();
 const a=reader(),b=reader();
 b.edit(3);
 a.create();
 assert.deepEqual(stored().tasks.map(t=>JSON.parse(t.layout).views.length),[1,0]);
});
