import {test} from 'node:test';import assert from 'node:assert/strict';import {workspaceLabel,reviewLabel,permissionWarning} from './view-status.js';
test('ready views keep stable text through brief reanalysis while initial work and failures remain explicit',()=>{
 assert.equal(workspaceLabel({snapshot:'s',pending:false,error:null}),'Ready');assert.equal(workspaceLabel({snapshot:'s',pending:true,error:null}),'Ready');
 assert.equal(reviewLabel({active:{},pending:false,error:null}),null);assert.equal(reviewLabel({active:{},pending:true,error:null}),null);
 assert.equal(reviewLabel({active:null,pending:true,error:null}),'Preparing comparison…');assert.equal(reviewLabel({active:null,pending:false,error:null}),null);
 assert.equal(workspaceLabel({snapshot:'s',pending:false,error:'bad'}),'Refresh failed; showing captured source');
});
test('comparison errors are accurate even if the active comparison has yet to render',()=>{
 assert.equal(reviewLabel({active:{},pending:false,error:{message:'bad'}}),'Comparison failed');
 assert.equal(reviewLabel({active:null,pending:false,error:{message:'bad'}}),'Comparison failed');
});
test('partial indexing identifies denied paths and counts omitted examples',()=>{
 const status={snapshot:'s',measurements:{permission_denied:{count:3,paths:['hidden','locked.py']}}};
 assert.equal(workspaceLabel(status),'Partial index');
 assert.equal(permissionWarning(status),'Permission denied. Skipped hidden, locked.py and 1 more.');
 assert.equal(permissionWarning({measurements:{}}),null);
});
