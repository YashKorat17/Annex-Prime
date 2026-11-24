<script lang="ts">
 import { Lock } from '@lucide/svelte';
 import { shot, type ShotName } from './screens';
 // A screenshot of AnnexOne in a browser window, its address bar showing the page's address. eager: the hero's, loaded at
 // once; the rest load as they come near. sizes: how wide it shows, so the browser picks the right file.
 let { name, alt, path = '', eager = false, sizes = '(min-width: 1200px) 1100px, 92vw', dark = false, class: cls = '' }: { name: ShotName; alt: string; path?: string; eager?: boolean; sizes?: string; dark?: boolean; class?: string } = $props();
 let img = $derived(shot(name));
</script>

<div class={['overflow-hidden rounded-[10px] border shadow-[0_40px_80px_-30px_rgba(0,0,0,.45)] sm:rounded-[14px]', dark ? 'border-white/15 bg-neutral-900' : 'border-black/10 bg-white', cls]}>
 <div class={['flex h-6 items-center gap-2 border-b px-2.5 sm:h-9 sm:gap-3 sm:px-4', dark ? 'border-white/10' : 'border-black/[.07] bg-neutral-50']} aria-hidden="true">
  <span class="flex gap-1 sm:gap-1.5"><span class="size-1.5 rounded-full bg-[#ff5f57] sm:size-2.5"></span><span class="size-1.5 rounded-full bg-[#febc2e] sm:size-2.5"></span><span class="size-1.5 rounded-full bg-[#28c840] sm:size-2.5"></span></span>
  <span class={['mx-auto flex h-4 w-1/2 max-w-[26rem] items-center justify-center gap-1 truncate rounded text-[8px] sm:h-6 sm:text-xs', dark ? 'bg-white/10 text-white/70' : 'bg-white text-neutral-500 ring-1 ring-black/[.06]']}><Lock class="size-2 shrink-0 sm:size-3"/>one.anxme.in/{path}</span>
  <span class="w-6 sm:w-12"></span>
 </div>
 <img src={img.src} srcset={img.srcset} {sizes} {alt} width="1440" height="900" loading={eager ? 'eager' : 'lazy'} fetchpriority={eager ? 'high' : undefined} decoding="async" class="block h-auto w-full"/>
</div>
