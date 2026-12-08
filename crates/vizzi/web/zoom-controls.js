const ZOOM_STEP = 1.2;

export function installZoomControls(surface, navigation, {fit, zoom}) {
  const document = surface.ownerDocument;
  const controls = document.createElement('div');
  controls.className = 'map-zoom';
  controls.setAttribute('role', 'group');
  controls.setAttribute('aria-label', 'Map zoom');

  function button(label, text, activate) {
    const element = document.createElement('button');
    element.type = 'button';
    element.setAttribute('aria-label', label);
    element.title = label;
    element.textContent = text;
    element.disabled = true;
    element.addEventListener('click', activate);
    return element;
  }

  const zoomOut = button('Zoom out', '−', () => zoom(1 / ZOOM_STEP));
  const percent = document.createElement('span');
  percent.className = 'map-zoom-level';
  percent.textContent = '100%';
  const zoomIn = button('Zoom in', '+', () => zoom(ZOOM_STEP));
  const fitButton = button('Zoom to fit', '', fit);
  fitButton.className = 'map-zoom-fit';
  const namespace = 'http://www.w3.org/2000/svg';
  const icon = document.createElementNS(namespace, 'svg');
  icon.setAttribute('viewBox', '0 0 24 24');
  icon.setAttribute('aria-hidden', 'true');
  const shape = document.createElementNS(namespace, 'path');
  // Material Symbols Outlined Fit Screen by Google, Apache-2.0.
  shape.setAttribute('d', 'M20.5 8.75v-3.25H17.25v-1.5h3.25q.6 0 1.05 .45t.45 1.05v3.25h-1.5Zm-18.5 0v-3.25q0-.6 .45-1.05t1.05-.45h3.25v1.5H3.5v3.25H2Zm15.25 11.25v-1.5h3.25v-3.25h1.5v3.25q0 .6-.45 1.05t-1.05 .45H17.25Zm-13.75 0q-.6 0-1.05-.45t-.45-1.05v-3.25h1.5v3.25h3.25v1.5H3.5Zm1.5-3v-10h14v10H5Zm1.5-1.5h11v-7H6.5v7Z');
  icon.append(shape);
  fitButton.append(icon);
  controls.append(zoomOut, percent, zoomIn, fitButton);
  navigation.prepend(controls);

  surface.addEventListener('keydown', event => {
    if (event.target !== surface || event.key !== 'Home' || fitButton.disabled) return;
    event.preventDefault();
    fit();
  });

  return {
    update(scale, ready, hasContent) {
      const percentage = scale * 100;
      percent.textContent = `${percentage < 1 ? Number(percentage.toFixed(2)) : Math.round(percentage)}%`;
      zoomIn.disabled = zoomOut.disabled = !ready;
      fitButton.disabled = !hasContent;
    },
    obstruction() {
      const surfaceRect = surface.getBoundingClientRect();
      const navigationRect = navigation.getBoundingClientRect();
      return {left: navigationRect.left - surfaceRect.left, top: navigationRect.top - surfaceRect.top};
    },
  };
}
