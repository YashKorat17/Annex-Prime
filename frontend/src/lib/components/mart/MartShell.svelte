<script lang="ts">
 import type { Snippet } from 'svelte';
 import { Clapperboard, Compass, House, LogIn, Search, Store, UserPlus } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { go, route } from '$lib/router.svelte';
 import { appLink, martPath, signInLink } from '$lib/mart';
 import MartGate from './MartGate.svelte';
 // Public AnnexMart's frame, as Instagram's on the web: a menu down the left (Home, Search and explore, Reels) with Log in and Sign up
 // under it on a computer; a top bar and a tab bar at the bottom on a phone. No workspace, no sidebar of the app: signing in and
 // registering open AnnexOne. full: the page uses the whole height (reels).
 let { children, full = false }: { children: Snippet; full?: boolean } = $props();
 let q = $state('');
 function search(e: SubmitEvent) { e.preventDefault(); const t = q.trim(); if (!t) { go(martPath('/explore')); return; } if (t.startsWith('#') && t.length > 1) go(martPath(`/tags/${encodeURIComponent(t.slice(1).toLowerCase())}`)); else go(`${martPath('/explore')}?q=${encodeURIComponent(t)}`); }
 const here = (p: string) => { const at = martPath(p); return p === '/' ? route.path === at || route.path === at + '/' : route.path === at || route.path.startsWith(at + '/'); };
 const nav = [['/', 'Home', House], ['/explore', 'Explore', Compass], ['/reels', 'Reels', Clapperboard]] as const;
</script>

<div class="min-h-dvh bg-background text-foreground">
 <!-- A computer: the menu down the left, icons alone until the screen is wide. -->
 <aside class="fixed inset-y-0 left-0 z-30 hidden w-[4.5rem] flex-col border-r bg-background px-3 py-6 md:flex xl:w-60">
  <a href={martPath('/')} class="mb-8 flex h-10 items-center gap-2.5 px-2" aria-label="AnnexMart home"><span class="grid size-8 shrink-0 place-items-center rounded-xl bg-gradient-to-br from-[#f58529] via-[#dd2a7b] to-[#515bd4] text-white"><Store class="size-4"/></span><span class="hidden text-xl font-semibold tracking-tight xl:inline" style="font-family: 'Georgia', serif">AnnexMart</span></a>
  <nav class="grid gap-1" aria-label="AnnexMart">
   {#each nav as [p, label, Icon] (p)}<a href={martPath(p)} class={['flex items-center gap-4 rounded-lg px-2.5 py-3 hover:bg-muted', here(p) && 'font-bold']} aria-current={here(p) ? 'page' : undefined}><Icon class="size-6 shrink-0" strokeWidth={here(p) ? 2.6 : 1.8}/><span class="hidden xl:inline">{label}</span></a>{/each}
   <a href={martPath('/explore')} class="flex items-center gap-4 rounded-lg px-2.5 py-3 hover:bg-muted xl:hidden" aria-label="Search"><Search class="size-6"/></a>
  </nav>
  <div class="mt-auto grid gap-2">
   <Button href={signInLink('/profile')} class="max-xl:size-10 max-xl:p-0" aria-label="Log in"><LogIn class="xl:hidden"/><span class="hidden xl:inline">Log in</span></Button>
   <Button href={signInLink('/profile', true)} variant="outline" class="max-xl:size-10 max-xl:p-0" aria-label="Sign up"><UserPlus class="xl:hidden"/><span class="hidden xl:inline">Sign up</span></Button>
   <a href={appLink('/')} class="label hidden px-1 pt-2 text-xs hover:underline xl:block">AnnexOne · ERP for jewellers</a>
  </div>
 </aside>

 <!-- A phone: the top bar. -->
 <header class="sticky top-0 z-20 flex h-14 items-center gap-2 border-b bg-background/95 px-3 backdrop-blur md:hidden">
  <a href={martPath('/')} class="flex shrink-0 items-center gap-2 font-semibold" aria-label="AnnexMart home"><span class="grid size-8 place-items-center rounded-xl bg-gradient-to-br from-[#f58529] via-[#dd2a7b] to-[#515bd4] text-white"><Store class="size-4"/></span><span class="text-lg" style="font-family: 'Georgia', serif">AnnexMart</span></a>
  <form class="relative ml-auto min-w-0 flex-1" onsubmit={search}><Search class="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="h-9 rounded-lg bg-muted pl-8" bind:value={q} placeholder="Search" aria-label="Search AnnexMart"/></form>
  <Button size="sm" href={signInLink('/profile')}>Log in</Button>
 </header>

 <main class={['md:pl-[4.5rem] xl:pl-60', full ? '' : 'pb-20 md:pb-8']}>{@render children()}</main>

 <!-- A phone: the tab bar. -->
 <nav class="fixed inset-x-0 bottom-0 z-30 flex h-14 items-center justify-around border-t bg-background pb-[env(safe-area-inset-bottom)] md:hidden" aria-label="AnnexMart">
  {#each nav as [p, label, Icon] (p)}<a href={martPath(p)} class="grid size-12 place-items-center" aria-label={label} aria-current={here(p) ? 'page' : undefined}><Icon class="size-6" strokeWidth={here(p) ? 2.6 : 1.8}/></a>{/each}
  <a href={signInLink('/profile', true)} class="grid size-12 place-items-center" aria-label="Sign up"><UserPlus class="size-6" strokeWidth={1.8}/></a>
 </nav>
</div>
<MartGate/>
