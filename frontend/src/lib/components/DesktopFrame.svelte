<script lang="ts">
 import { desktop, desktopFrame } from '$lib/desktop';
 // AnnexOne Desktop's title bar (desktop.ts): the app's window has no Windows frame, so the page draws one, with the round close,
 // minimize and maximize buttons on the left. The strip drags the window and a double click on it maximizes or restores it
 // (CSS -webkit-app-region, which WebView2 treats as the window's caption); the buttons ask the app through window.annexoneDesktop.
 // It sits over the room every layout keeps at the top for it (--titlebar-h through --safe-top, app.css), with a line below.
 let focused = $state(document.hasFocus());
 let title = $state(document.title);
 $effect(() => {
  // The page's own title (Settings · AnnexOne…) shows in the middle, as a window's caption does.
  const watch = new MutationObserver(() => title = document.title);
  const head = document.querySelector('title');
  if (head) watch.observe(head, { childList: true, characterData: true, subtree: true });
  return () => watch.disconnect();
 });
 const controls = desktop?.window;
</script>
<svelte:window onfocus={()=>focused=true} onblur={()=>focused=false}/>
{#if desktopFrame && controls}
 <div class="desktop-titlebar no-print">
  <div class={['traffic', !focused && 'idle']}>
   <button type="button" class="light close" aria-label="Close" title="Close" onclick={()=>controls.close()}><svg viewBox="0 0 10 10" aria-hidden="true"><path d="M2.6 2.6l4.8 4.8M7.4 2.6L2.6 7.4"/></svg></button>
   <button type="button" class="light min" aria-label="Minimize" title="Minimize" onclick={()=>controls.minimize()}><svg viewBox="0 0 10 10" aria-hidden="true"><path d="M2.2 5h5.6"/></svg></button>
   <button type="button" class="light max" aria-label="Maximize or restore" title="Maximize" onclick={()=>controls.maximize()}><svg viewBox="0 0 10 10" aria-hidden="true"><path class="fill" d="M2.4 6.8V2.4h4.4zM7.6 3.2v4.4H3.2z"/></svg></button>
  </div>
  <span class="caption">{title}</span>
 </div>
{/if}

<style>
 .desktop-titlebar {
  position: fixed; inset: 0 0 auto 0; z-index: 70; height: var(--titlebar-h);
  display: flex; align-items: center; padding: 0 0.75rem;
  background: rgb(255 255 255 / 0.97); border-bottom: 1px solid var(--border);
  -webkit-app-region: drag; user-select: none;
 }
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
 .caption {
  position: absolute; left: 50%; transform: translateX(-50%); max-width: 50%;
  overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
  font-size: 0.75rem; font-weight: 500; color: var(--muted-foreground); pointer-events: none;
 }
</style>
