function openLegacyFileLink() {
  if (location.pathname !== '/explore' || !new URLSearchParams(location.hash.slice(1)).has('editor-file')) {
    return false;
  }
  location.replace('/browse' + location.search + location.hash);
  return true;
}

if (!openLegacyFileLink()) {
  window.addEventListener('hashchange', openLegacyFileLink);
  await import('/visual-workspace.js');
}
