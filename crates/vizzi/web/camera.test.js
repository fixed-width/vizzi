import {test} from 'node:test';import assert from 'node:assert/strict';
import {readableMapCamera,fitContent,zoomCamera,jumpCamera,splitFraction} from './camera.js';

test('content fit uses the larger unobstructed scale with room around the bounds',()=>{
 const viewport={width:800,height:500}, obstruction={left:620,top:340};
 const wide={x:-100,y:50,width:400,height:100};
 const tall={x:-100,y:50,width:100,height:300};
 const above=fitContent(wide,viewport,obstruction), left=fitContent(tall,viewport,obstruction);
 assert.equal(above.scale,1.92);
 assert.ok(above.y+(wide.y+wide.height)*above.scale<=obstruction.top-16);
 assert.equal(left.scale,1.56);
 assert.ok(left.x+(tall.x+tall.width)*left.scale<=obstruction.left-16);
 assert.equal(fitContent({x:0,y:0,width:10,height:10},viewport,obstruction).scale,4);
 assert.deepEqual(fitContent({x:0,y:0,width:100,height:100},viewport,obstruction,1.5),{x:325,y:175,scale:1.5});
});

test('fit centres content that overflows at the manual zoom floor',()=>{
 const bounds={x:-500000,y:-500000,width:1000000,height:1000000};
 assert.deepEqual(fitContent(bounds,{width:800,height:500},{left:620,top:340}),{x:400,y:250,scale:.001});
});
test('fit preserves a margin in a small viewport even if the navigation occupies one side',()=>{
 const bounds={x:0,y:0,width:100,height:100};
 assert.deepEqual(fitContent(bounds,{width:40,height:40},{left:0,top:20}),{x:15,y:5,scale:.1});
 assert.deepEqual(fitContent(bounds,{width:40,height:40},{left:20,top:0}),{x:5,y:15,scale:.1});
});
test('fit prefers using the full viewport width when both clear regions yield the same scale',()=>{
 const camera=fitContent({x:0,y:0,width:400,height:400},{width:800,height:800},{left:620,top:620});
 assert.deepEqual(camera,{x:106,y:16,scale:1.47});
});
test('content that just fits at the zoom floor still clears the controls',()=>{
 const above=fitContent({x:0,y:0,width:200000,height:248000},{width:800,height:500},{left:1,top:280});
 const left=fitContent({x:0,y:0,width:248000,height:200000},{width:500,height:800},{left:280,top:1});
 assert.deepEqual(above,{x:300,y:16,scale:.001});
 assert.deepEqual(left,{x:16,y:300,scale:.001});
});
test('initial Browse framing keeps labels readable',()=>{
 assert.deepEqual(readableMapCamera(1000,2000,500,500),{x:18,y:22,scale:.55});
 assert.deepEqual(readableMapCamera(10,10,500,500),{x:242.5,y:242.5,scale:1.5});
 assert.ok(Number.isFinite(readableMapCamera(0,0,0,0).scale));
});
test('zoom anchors the world point and jump centres a distant region at the current zoom',()=>{
 const camera={x:20,y:30,scale:.5},point={x:100,y:90};const zoom=zoomCamera(camera,point,2);
 assert.equal((point.x-zoom.x)/zoom.scale,(point.x-camera.x)/camera.scale);assert.equal((point.y-zoom.y)/zoom.scale,(point.y-camera.y)/camera.scale);
 assert.equal(zoomCamera(camera,point,100).scale,4);assert.equal(zoomCamera(camera,point,0).scale,.001);
 assert.deepEqual(jumpCamera(camera,{x:900,y:800},400,300),{x:-250,y:-250,scale:.5});
});
test('split ratios clamp to usable bounds even for narrow containers and bad stored preferences',()=>{
 assert.equal(splitFraction(.5,1000,200,200),.5);assert.equal(splitFraction(0,1000,200,200),.2);assert.equal(splitFraction(1,1000,200,200),.8);
 assert.equal(splitFraction(NaN,1000,200,200),.5);assert.ok(splitFraction(1,100,200,200)<=.9);
});

test('zoom around offset cameras is exact',()=>{
 const camera={x:23,y:-17,scale:1.3},point={x:147,y:93},zoom=zoomCamera(camera,point,1.2);
 assert.equal(zoom.scale,1.56);assert.ok(Math.abs(zoom.x-(-1.8))<1e-10);assert.ok(Math.abs(zoom.y-(-39))<1e-10);
});
