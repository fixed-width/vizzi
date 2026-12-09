const clamp=(value,min,max)=>Math.max(min,Math.min(max,value));
export const MIN_SCALE = .001, MAX_SCALE = 4;
export const READABLE_MAP_MIN_SCALE = .55;
export const clampScale = scale => clamp(scale, MIN_SCALE, MAX_SCALE);

export function fitContent(bounds, {width, height}, obstruction, maximumScale = MAX_SCALE) {
  const regions = obstruction ? [
    {width, height: obstruction.top},
    {width: obstruction.left, height},
  ] : [{width, height}];
  let best = {scale: 0};
  for (const region of regions) {
    const marginX = Math.min(16, region.width / 4);
    const marginY = Math.min(16, region.height / 4);
    const scale = Math.min((region.width - 2 * marginX) / bounds.width,
      (region.height - 2 * marginY) / bounds.height);
    if (scale > best.scale) best = {...region, marginX, marginY, scale};
  }
  const scale = clamp(best.scale, MIN_SCALE, maximumScale);
  const halfWidth = bounds.width * scale / 2, halfHeight = bounds.height * scale / 2;
  const x = best.scale < MIN_SCALE ? width / 2 :
    Math.min(width / 2, best.width - best.marginX - halfWidth);
  const y = best.scale < MIN_SCALE ? height / 2 :
    Math.min(height / 2, best.height - best.marginY - halfHeight);
  return {x: x - bounds.x * scale - halfWidth, y: y - bounds.y * scale - halfHeight, scale};
}

export function readableMapCamera(worldWidth,worldHeight,width,height) {
  const scale=clamp(Math.min(Math.max(1,width-36)/Math.max(1,worldWidth),Math.max(1,height-44)/Math.max(1,worldHeight)),READABLE_MAP_MIN_SCALE,1.5);
  return {x:Math.max(18,(width-worldWidth*scale)/2),y:Math.max(22,(height-worldHeight*scale)/2),scale};
}
export function zoomCamera(camera,point,factor) {
  const scale=clampScale(camera.scale*factor);
  return {x:point.x-(point.x-camera.x)*scale/camera.scale,y:point.y-(point.y-camera.y)*scale/camera.scale,scale};
}
export function jumpCamera(camera,world,width,height) {
  return {x:width/2-world.x*camera.scale,y:height/2-world.y*camera.scale,scale:camera.scale};
}

export function hasZoomModifier(event) {
  return event.ctrlKey || event.metaKey;
}

export function installCameraGestures(surface, {
  pan, zoom, changed, accepts = () => true, acceptsZoom = accepts, acceptsTouch = accepts, cancelDrag,
}) {
  const point = event => {
    const bounds = surface.getBoundingClientRect();
    return { x: event.clientX - bounds.left, y: event.clientY - bounds.top };
  };
  const ownsMapPinch = installTouchPinch(surface, { point, pan, zoom, changed, acceptsTouch, cancelDrag });
  let webkitPinch = null;
  let controlHeld = false;
  let touchingSurface = false;
  const view = surface.ownerDocument.defaultView;
  const trackControl = event => { controlHeld = event.ctrlKey; };
  const nativeTouchActive = () => touchingSurface && !ownsMapPinch();
  // WebKit emits gesture events for both trackpad and touchscreen pinches.
  const trackTouches = event => {
    touchingSurface = Array.from(event.touches).some(touch => surface.contains(touch.target));
    if (nativeTouchActive()) webkitPinch = null;
  };
  for (const type of ["touchstart", "touchend", "touchcancel"]) {
    view.addEventListener(type, trackTouches, { capture: true, passive: true });
  }
  view.addEventListener("keydown", trackControl, true);
  view.addEventListener("keyup", trackControl, true);
  view.addEventListener("blur", () => {
    controlHeld = false;
    touchingSurface = false;
    webkitPinch = null;
  });

  surface.addEventListener("wheel", event => {
    const acceptsWheel = hasZoomModifier(event) ? acceptsZoom : accepts;
    if (!acceptsWheel(event.target) || (event.ctrlKey && nativeTouchActive())) return;
    event.preventDefault();
    if (event.ctrlKey && (webkitPinch || ownsMapPinch())) return;

    const { deltaMode, deltaX, deltaY } = event;
    const line = deltaMode === WheelEvent.DOM_DELTA_LINE ? 16 : 1;
    const page = deltaMode === WheelEvent.DOM_DELTA_PAGE;
    const dy = deltaY * (page ? surface.clientHeight : line);
    if (event.altKey && !event.ctrlKey && !event.metaKey) {
      if (!deltaX && !deltaY) return;
      const dx = deltaX * (page ? surface.clientWidth : line);
      pan(-dx, -dy);
    } else {
      if (!deltaY) return;
      // Cap ambiguous Ctrl+wheel input in case the Control key was pressed outside the page.
      const pinch = event.ctrlKey && !controlHeld && deltaMode === WheelEvent.DOM_DELTA_PIXEL;
      const step = pinch ? clamp(-dy / 100, -0.2, 0.2) : -dy * 0.0015;
      zoom(point(event), Math.exp(step));
    }
    changed();
  }, { passive: false });

  surface.addEventListener("gesturestart", event => {
    if (!acceptsZoom(event.target) || nativeTouchActive()) return;
    event.preventDefault();
    webkitPinch = { scale: 1, touchscreen: ownsMapPinch() };
  }, { passive: false });
  surface.addEventListener("gesturechange", event => {
    if (!webkitPinch) return;
    event.preventDefault();
    if (ownsMapPinch()) webkitPinch.touchscreen = true;
    if (webkitPinch.touchscreen || !Number.isFinite(event.scale) || event.scale <= 0 || event.scale === webkitPinch.scale) return;
    const factor = event.scale / webkitPinch.scale;
    webkitPinch.scale = event.scale;
    zoom(point(event), factor);
    changed();
  }, { passive: false });
  surface.addEventListener("gestureend", event => {
    if (!webkitPinch) return;
    event.preventDefault();
    webkitPinch = null;
  }, { passive: false });
}

function installTouchPinch(surface, { point, pan, zoom, changed, acceptsTouch, cancelDrag }) {
  const contacts = new Map();
  let pinching = false;
  let previous = null;
  const pair = () => {
    if (contacts.size !== 2) return null;
    const [a, b] = contacts.values();
    return { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, distance: Math.hypot(a.x - b.x, a.y - b.y) };
  };

  surface.addEventListener("pointerdown", event => {
    if (event.pointerType !== "touch" || !acceptsTouch(event.target)) return;
    contacts.set(event.pointerId, point(event));
    if (!pinching && contacts.size === 2) {
      pinching = true;
      cancelDrag();
    }
    if (!pinching) return;
    previous = pair();
    surface.setPointerCapture(event.pointerId);
    event.stopImmediatePropagation();
  }, true);
  surface.addEventListener("pointermove", event => {
    if (!contacts.has(event.pointerId)) return;
    contacts.set(event.pointerId, point(event));
    if (!pinching) return;
    event.stopImmediatePropagation();
    const next = pair();
    if (next && previous) {
      if (next.distance && previous.distance && next.distance !== previous.distance) {
        zoom(previous, next.distance / previous.distance);
      }
      pan(next.x - previous.x, next.y - previous.y);
      changed();
    }
    previous = next;
  }, true);
  const end = event => {
    if (event.type === "lostpointercapture" && event.target !== surface) return;
    if (!contacts.delete(event.pointerId) || !pinching) return;
    event.stopImmediatePropagation();
    previous = pair();
    pinching = contacts.size > 0;
  };
  for (const type of ["pointerup", "pointercancel", "lostpointercapture"]) {
    surface.addEventListener(type, end, true);
  }
  return () => pinching;
}

export function splitFraction(value,extent,before,after) {
  const minimum=Math.min(.45,before/Math.max(1,extent)),maximum=1-Math.min(.45,after/Math.max(1,extent));
  return clamp(Number.isFinite(value)?value:.5,minimum,maximum);
}
