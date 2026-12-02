<script lang="ts">
 import { desktop, desktopFrame } from '$lib/desktop';
 import { route, go } from '$lib/router.svelte';
 // AnnexOne Desktop's title bar (desktop.ts): the app's window has no Windows frame, so the page draws one, with the round close,
 // minimize and maximize buttons on the left. The strip drags the window and a double click on it maximizes or restores it
 // (CSS -webkit-app-region, which WebView2 treats as the window's caption); the buttons ask the app through window.annexoneDesktop.
 // It sits over the room every layout keeps at the top for it (--titlebar-h through --safe-top, app.css), with a line below.
 // In the middle, a rounded address bar as Safari has, plus Safari-style browser tabs and a + New Tab button (Ctrl+T / Ctrl+W).
 let focused = $state(document.hasFocus());
 let title = $state(document.title);
 type Tab = { id: string; title: string; url: string };
 const tabsKey = 'annexone-desktop-tabs';
 const loadTabs = (): { tabs: Tab[]; active: string } => {
  const here = location.pathname + location.search + location.hash;
  try {
   const raw = JSON.parse(sessionStorage.getItem(tabsKey) || '{}');
   if (Array.isArray(raw.tabs) && raw.tabs.length) return { tabs: raw.tabs, active: raw.active || raw.tabs[0].id };
  } catch { /* no storage */ }
  const id = crypto.randomUUID();
  return { tabs: [{ id, title: document.title.replace(/ · AnnexOne$/, '') || 'AnnexOne', url: here }], active: id };
 };
 const initTabs = loadTabs();
 let tabs = $state<Tab[]>(initTabs.tabs);
 let activeTab = $state(initTabs.active);
 $effect(() => {
  try { sessionStorage.setItem(tabsKey, JSON.stringify({ tabs: $state.snapshot(tabs), active: activeTab })); } catch { /* no storage */ }
 });
 $effect(() => {
  const here = route.path + location.search + location.hash;
  const cleanTitle = title.replace(/ · AnnexOne$/, '') || 'AnnexOne';
  const cur = tabs.find(t => t.id === activeTab);
  if (cur) { cur.url = here; cur.title = cleanTitle; }
 });
 function newTab(url = '/') {
  const id = crypto.randomUUID();
  tabs.push({ id, title: 'New tab', url });
  activeTab = id;
  go(url);
 }
 function switchTab(id: string) {
  const t = tabs.find(x => x.id === id);
  if (!t) return;
  activeTab = id;
  if (t.url !== route.path + location.search + location.hash) go(t.url);
 }
 function closeTab(id: string, e?: MouseEvent) {
  e?.stopPropagation();
  if (tabs.length <= 1) return;
  const idx = tabs.findIndex(x => x.id === id);
  tabs = tabs.filter(x => x.id !== id);
  if (activeTab === id) {
   const next = tabs[Math.min(idx, tabs.length - 1)];
   if (next) switchTab(next.id);
  }
 }
 function onKey(e: KeyboardEvent) {
  if (!desktopFrame) return;
  if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey) {
   if (e.key.toLowerCase() === 't') { e.preventDefault(); newTab('/'); }
   else if (e.key.toLowerCase() === 'w' && tabs.length > 1) { e.preventDefault(); closeTab(activeTab); }
  }
 }
 $effect(() => {
  // The page's own title (Settings · AnnexOne…) shows in the middle, as a window's caption does.
  const watch = new MutationObserver(() => title = document.title);
  const head = document.querySelector('title');
  if (head) watch.observe(head, { childList: true, characterData: true, subtree: true });
  return () => watch.disconnect();
 });
 const controls = desktop?.window;
 const secure = location.protocol === 'https:' || ['localhost', '127.0.0.1'].includes(location.hostname);
 let copied = $state(false);
 async function copyAddress() {
  try { await navigator.clipboard.writeText(location.href); copied = true; setTimeout(() => copied = false, 1400); } catch { /* the clipboard is not open to this page */ }
 }
</script>
<svelte:window onfocus={()=>focused=true} onblur={()=>focused=false} onkeydown={onKey}/>
{#if desktopFrame && controls}
 <div class="desktop-titlebar no-print">
  <div class={['traffic', !focused && 'idle']}>
   <button type="button" class="light close" aria-label="Close" title="Close" onclick={()=>controls.close()}><svg viewBox="0 0 10 10" aria-hidden="true"><path d="M2.6 2.6l4.8 4.8M7.4 2.6L2.6 7.4"/></svg></button>
   <button type="button" class="light min" aria-label="Minimize" title="Minimize" onclick={()=>controls.minimize()}><svg viewBox="0 0 10 10" aria-hidden="true"><path d="M2.2 5h5.6"/></svg></button>
   <button type="button" class="light max" aria-label="Maximize or restore" title="Maximize" onclick={()=>controls.maximize()}><svg viewBox="0 0 10 10" aria-hidden="true"><path class="fill" d="M2.4 6.8V2.4h4.4zM7.6 3.2v4.4H3.2z"/></svg></button>
  </div>
  <div class="tabs" role="tablist" aria-label="Browser tabs">
   {#each tabs as t (t.id)}
    <div class={['tab', t.id === activeTab && 'active']} role="tab" aria-selected={t.id === activeTab} tabindex="0" title={t.title} onclick={()=>switchTab(t.id)} onkeydown={e=>{if(e.key==='Enter'||e.key===' ')switchTab(t.id)}}>
     <span class="tab-title">{t.title}</span>
     {#if tabs.length > 1}<button type="button" class="tab-close" aria-label={`Close ${t.title}`} onclick={e=>closeTab(t.id,e)}>×</button>{/if}
    </div>
   {/each}
   <button type="button" class="tab-new" aria-label="New tab" title="New tab (Ctrl+T)" onclick={()=>newTab('/')}>+</button>
  </div>
  <button type="button" class={['address', copied && 'copied']} title={copied ? 'Address copied' : `${location.href} · click to copy`} onclick={copyAddress}>
   {#if secure}
    <svg class="lock" viewBox="0 0 16 16" aria-label="Secure connection"><rect x="3.25" y="7" width="9.5" height="7" rx="1.75"/><path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2"/></svg>
   {:else}
    <svg class="lock open" viewBox="0 0 16 16" aria-label="Not secure"><rect x="3.25" y="7" width="9.5" height="7" rx="1.75"/><path d="M5.5 7V5a2.5 2.5 0 0 1 4.9-.7"/></svg><span class="warn">Not secure</span>
   {/if}
   <span class="title">{copied ? 'Address copied' : title.replace(/ · AnnexOne$/, '')}</span>
   <span class="host">{location.host}</span>
  </button>
 </div>
{/if}

<style>
 .desktop-titlebar {
  position: fixed; inset: 0 0 auto 0; z-index: 70; height: var(--titlebar-h);
  display: flex; align-items: center; gap: 0.5rem; padding: 0 0.75rem;
  background: rgb(255 255 255 / 0.97); border-bottom: 1px solid var(--border);
  -webkit-app-region: drag; user-select: none;
 }
 .tabs {
  display: flex; align-items: center; gap: 0.25rem; min-width: 0; max-width: 38vw; overflow-x: auto; scrollbar-width: none;
  -webkit-app-region: no-drag;
 }
 .tabs::-webkit-scrollbar { display: none; }
 .tab {
  display: inline-flex; align-items: center; gap: 0.25rem; max-width: 9.5rem; height: 1.5rem; padding: 0 0.45rem;
  border-radius: 0.375rem; font-size: 0.72rem; color: #52525b; background: transparent; cursor: default;
  border: 1px solid transparent; transition: background-color 120ms ease;
 }
 .tab:hover { background: rgb(0 0 0 / 0.05); }
 .tab.active { background: rgb(0 0 0 / 0.07); color: #18181b; border-color: rgb(0 0 0 / 0.08); font-weight: 500; }
 .tab-title { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
 .tab-close { display: grid; place-items: center; width: 0.95rem; height: 0.95rem; border-radius: 9999px; font-size: 0.8rem; line-height: 1; color: #71717a; }
 .tab-close:hover { background: rgb(0 0 0 / 0.12); color: #18181b; }
 .tab-new {
  display: grid; place-items: center; flex-shrink: 0; width: 1.5rem; height: 1.5rem; border-radius: 0.375rem;
  font-size: 0.95rem; line-height: 1; color: #52525b; cursor: default;
 }
 .tab-new:hover { background: rgb(0 0 0 / 0.07); color: #18181b; }
 .traffic { display: flex; gap: 0.5rem; -webkit-app-region: no-drag; }
 .light {
  display: grid; place-items: center; width: 0.8125rem; height: 0.8125rem; border-radius: 9999px; padding: 0;
  border: 0.5px solid rgb(0 0 0 / 0.18); cursor: default; -webkit-app-region: no-drag;
 }
 .close { background: #ff5f57; border-color: #e2463f; }
 .min { background: #febc2e; border-color: #e1a116; }
 .max { background: #28c840; border-color: #14ae2b; }
 .traffic.idle .light { background: #dddddd; border-color: #c9c9c9; }
 .light svg { width: 0.5rem; height: 0.5rem; opacity: 0; fill: none; stroke: rgb(0 0 0 / 0.55); stroke-width: 1.2; stroke-linecap: round; }
 .light svg .fill { fill: rgb(0 0 0 / 0.55); stroke: none; }
 /* As on a Mac, the signs show while the pointer is over the three. */
 .traffic:hover .light svg, .light:focus-visible svg { opacity: 1; }
 .traffic.idle:hover .close { background: #ff5f57; border-color: #e2463f; }
 .traffic.idle:hover .min { background: #febc2e; border-color: #e1a116; }
 .traffic.idle:hover .max { background: #28c840; border-color: #14ae2b; }
 .light:active { filter: brightness(0.85); }
 .light:focus-visible { outline: 2px solid var(--ring); outline-offset: 1px; }
 /* Safari's address bar: a soft rounded field in the middle of the bar, wider when there is room. */
 .address {
  position: absolute; left: 50%; transform: translateX(-50%);
  display: inline-flex; align-items: center; justify-content: center; gap: 0.4rem;
  width: min(36rem, 46vw); height: 1.5rem; padding: 0 0.75rem; border-radius: 0.375rem;
  border: 1px solid rgb(0 0 0 / 0.06); background: rgb(0 0 0 / 0.045);
  box-shadow: inset 0 1px 1px rgb(0 0 0 / 0.04);
  font-size: 0.75rem; line-height: 1; color: #3f3f46; cursor: default; -webkit-app-region: no-drag;
  transition: background-color 150ms ease, box-shadow 150ms ease;
 }
 .address:hover { background: rgb(0 0 0 / 0.07); }
 .address:focus-visible { outline: 2px solid var(--ring); outline-offset: 1px; }
 .address.copied { background: rgb(16 185 129 / 0.12); color: #065f46; }
 .lock { width: 0.75rem; height: 0.75rem; flex-shrink: 0; fill: none; stroke: #71717a; stroke-width: 1.5; stroke-linecap: round; }
 .lock rect { fill: #a1a1aa; stroke: none; }
 .lock.open rect { fill: #d97706; }
 .lock.open { stroke: #d97706; }
 .warn { color: #b45309; font-weight: 500; flex-shrink: 0; }
 .title { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 500; }
 .host { flex-shrink: 0; color: #a1a1aa; }
 .host::before { content: '·'; margin-right: 0.4rem; }
 @media (max-width: 760px) { .host { display: none; } }
</style>
