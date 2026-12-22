import { fetchRead } from './read-retry.js';

const views = [
 {id: 'source', label: 'Browse', href: '/browse'},
 {id: 'calls', label: 'Explore', href: '/explore'},
 {id: 'architecture', label: 'Architecture', href: '/architecture'},
 {id: 'matrix', label: 'Dependencies', href: '/dependencies'},
 {id: 'review', label: 'Compare', href: '/compare'},
 {id: 'locations', label: 'Saved locations', href: '/investigate#saved'},
];

// Full-page navigation replaces the document. Each view supplies its own
// bounded, serializable reading position and checks it against the live host.
function rememberPosition(win, id, capture, {encode,decode,compact,limit=512*1024}={}) {
 const key = 'vizzi.view.' + id + '.v1';
 function storePosition(full) {
  try {
   const saved = capture();
   if (!saved) return false;
   function write(position) {
    const json = JSON.stringify(position,encode);
    if (json.length>limit) return false;
    try { win.sessionStorage.setItem(key,json); return true; } catch { return false; }
   }
   return write(saved) || (!full && compact && write(compact(saved)));
  } catch { return false; }
 }
 win.addEventListener('pagehide', () => {
  try {
   win.sessionStorage.removeItem(key);
   storePosition(false);
  } catch { /* Storage is optional in embedded and private browsing. */ }
 });
 function take() {
  try {
   const raw = win.sessionStorage.getItem(key);
   win.sessionStorage.removeItem(key);
   if (!raw || raw.length>limit || win.performance.getEntriesByType('navigation')[0]?.type==='reload') return;
   return JSON.parse(raw,decode);
  } catch { return undefined; }
 }
 take.canRetain = () => {
  if (!storePosition(true)) return false;
  win.sessionStorage.removeItem(key);
  return true;
 };
 return take;
}

// Pages supply their existing controls; common navigation and menu behaviour live here.
export function installAppHeader(root, onArchitecture = () => {}) {
 const current = root.dataset.appView === 'setup' ? {id:'setup', label:'Project setup'}
  : views.find(view => view.id === root.dataset.appView);
 if (!current) throw new Error('Unknown header view');
 const document = root.ownerDocument;
 const controls = root.querySelector('[data-header-controls]');
 if (!controls) throw new Error('Header controls are missing');
 const extra = root.querySelector('template[data-header-settings]');
 const bar = document.createElement('div');
 bar.className = 'app-bar';
 const brand = document.createElement('a');
 brand.className = 'brand';
 brand.href = '/';
 brand.textContent = 'vizzi';
 brand.setAttribute('aria-label', 'Vizzi home');
 const navigation = document.createElement('nav');
 navigation.className = 'view-navigation';
 navigation.setAttribute('aria-label', 'View modes');
 for (const view of views) {
  const link = document.createElement('a');
  link.href = view.href;
  link.textContent = view.label;
  if (view.id === current.id) link.setAttribute('aria-current', 'page');
  navigation.append(link);
 }
 const architecture = navigation.querySelector('a[href="/architecture"]');
 const nextLink = architecture.nextElementSibling;
 architecture.remove();
 root.dataset.architecture = 'pending';
 function renderArchitecture(available) {
  if (available && !architecture.parentNode) navigation.insertBefore(architecture,nextLink);
  if (!available && architecture.parentNode) {
   const focused = document.activeElement === architecture;
   architecture.remove();
   if (focused) nextLink.focus({preventScroll:true});
  }
  root.dataset.architecture = available ? 'available' : 'unavailable';
  onArchitecture(available);
 }

 // Status changes can outpace discovery. A stale result must never decide
 // which destinations are offered for a newer capture.
 let checked, request;
 async function observe(snapshot) {
  if (snapshot === checked) return;
  request?.abort();
  checked = snapshot;
  renderArchitecture(false);
  if (!snapshot) return;
  request = new AbortController();
  const {signal} = request;
  root.dataset.architecture = 'pending';
  try {
   const response = await fetchRead('/api/architecture/availability?' + new URLSearchParams({snapshot}),{signal});
   if (!response.ok) throw new Error('Architecture availability could not be read');
   const result = await response.json();
   if (signal.aborted) return;
   if (result.snapshot !== snapshot) throw new Error('Architecture response belongs to another capture');
   renderArchitecture(result.available === true);
  } catch {
   if (signal.aborted) return;
   checked = undefined;
   renderArchitecture(false);
  }
 }
 const settings = document.createElement('details');
 settings.id = 'workspace-settings';
 settings.className = 'app-menu';
 settings.innerHTML = `<summary aria-label="Settings" title="Settings">
   <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" aria-hidden="true" focusable="false">
    <path d="M10.25 2h3.5l.5 2.75 1.25.5 2.3-1.55 2.5 2.5-1.55 2.3.5 1.25 2.75.5v3.5l-2.75.5-.5 1.25 1.55 2.3-2.5 2.5-2.3-1.55-1.25.5-.5 2.75h-3.5l-.5-2.75-1.25-.5-2.3 1.55-2.5-2.5 1.55-2.3-.5-1.25-2.75-.5v-3.5l2.75-.5.5-1.25-1.55-2.3 2.5-2.5 2.3 1.55 1.25-.5z"/>
    <circle cx="12" cy="12" r="3.25"/>
   </svg>
  </summary>
  <div><label>Theme<select id="theme" aria-label="Theme"><option value="system">System</option><option value="light">Light</option><option value="dark">Dark</option></select></label></div>`;
 if (extra) settings.lastElementChild.append(extra.content);
 if (current.id !== 'setup') {
  const link = document.createElement('a');
  link.href = '/setup';
  link.textContent = 'Project setup';
  settings.lastElementChild.append(link);
 }
 bar.append(brand, navigation, settings);
 controls.classList.add('mode-toolbar');
 controls.setAttribute('role', 'group');
 controls.setAttribute('aria-label', current.label + ' controls');
 root.className = 'app-header';
 root.replaceChildren(bar, controls);

 const menus = [...root.querySelectorAll('.app-menu')];
 for (const menu of menus) menu.addEventListener('toggle', () => {
  if (menu.open) for (const other of menus) if (other !== menu) other.open = false;
 });
 document.addEventListener('keydown', event => {
  if (event.key !== 'Escape') return;
  for (const menu of menus) if (menu.open) {
   menu.open = false;
   menu.querySelector('summary').focus();
  }
 });
 document.addEventListener('pointerdown', event => {
  for (const menu of menus) if (!menu.contains(event.target)) menu.open = false;
 });
 return {
  observe,
  rememberPosition: (capture,options) => rememberPosition(document.defaultView,current.id,capture,options),
  showArchitecture(available) {
   request?.abort();
   checked = undefined;
   renderArchitecture(available);
  },
  get architecture() { return !!architecture.parentNode; },
 };
}
