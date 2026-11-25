<script lang="ts">
 import type { Snippet } from 'svelte';
 import { Search, Store } from '@lucide/svelte';
 import { Input } from '$lib/components/ui/input';
 import { Button } from '$lib/components/ui/button';
 import { go } from '$lib/router.svelte';
 // Public AnnexMart's frame: its name (to the directory), a search (a business by name, @handle or city; #hashtag opens its page), and
 // AnnexOne's own way in.
 let {children}:{children:Snippet}=$props();
 let q=$state('');
 function search(e:SubmitEvent){e.preventDefault();const t=q.trim();if(!t)return;if(t.startsWith('#')&&t.length>1)go(`/m/tags/${encodeURIComponent(t.slice(1).toLowerCase())}`);else go(`/m?q=${encodeURIComponent(t)}`)}
</script>
<div class="min-h-dvh bg-background">
 <header class="sticky top-0 z-20 border-b bg-background/95 backdrop-blur">
  <div class="mx-auto flex h-14 max-w-5xl items-center gap-3 px-4">
   <a href="/m" class="flex shrink-0 items-center gap-2 font-semibold"><span class="grid size-8 place-items-center rounded-lg bg-black text-white"><Store class="size-4"/></span><span>AnnexMart</span></a>
   <form class="relative min-w-0 flex-1" onsubmit={search}><Search class="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="h-9 pl-8" bind:value={q} placeholder="Search a business, @handle or #hashtag" aria-label="Search AnnexMart"/></form>
   <Button size="sm" variant="ghost" href="/" class="max-sm:hidden">AnnexOne</Button>
   <Button size="sm" href="/login">Sign in</Button>
  </div>
 </header>
 <main class="mx-auto max-w-5xl px-4 py-6">{@render children()}</main>
 <footer class="label border-t py-6 text-center text-xs">AnnexMart by <a href="/" class="underline">AnnexOne</a> · Business ERP for gold, silver and general trade</footer>
</div>
