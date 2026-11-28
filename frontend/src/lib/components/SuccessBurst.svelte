<script lang="ts">
 import { success } from '$lib/success.svelte';
 // A tick that draws itself inside a ring that bursts into sparks, over the middle of the page for 1.3 seconds after a save.
 // It never takes a click (pointer-events-none), and screen readers hear its words once. With reduced motion it only shows.
 let shown=$state(0);let text=$state('');let timer:ReturnType<typeof setTimeout>|undefined;
 $effect(()=>{const n=success.n;if(!n)return;text=success.text;shown=n;clearTimeout(timer);timer=setTimeout(()=>shown=0,1300);return()=>clearTimeout(timer)});
 const sparks=Array.from({length:10},(_,i)=>i*36);
</script>

{#if shown}{#key shown}
<div class="burst pointer-events-none fixed inset-0 z-[100] grid place-items-center no-print" role="status" aria-live="polite">
 <div class="card grid justify-items-center gap-2 rounded-2xl border bg-background px-8 py-6 shadow-lg">
  <div class="relative size-16 text-green-600">
   <span class="ring absolute inset-0 rounded-full border-4 border-green-500"></span>
   {#each sparks as a (a)}<span class="spark absolute top-1/2 left-1/2 size-1.5 rounded-full bg-green-500" style:--a={`${a}deg`}></span>{/each}
   <svg viewBox="0 0 52 52" class="relative size-16" aria-hidden="true"><circle class="circle" cx="26" cy="26" r="23" fill="none" stroke="currentColor" stroke-width="3"/><path class="tick" fill="none" stroke="currentColor" stroke-width="4" stroke-linecap="round" stroke-linejoin="round" d="M15 27l7 7 15-16"/></svg>
  </div>
  <span class="text-sm font-semibold">{text}</span>
 </div>
</div>
{/key}{/if}

<style>
 .burst{animation:fade 1.3s ease forwards}
 .card{animation:pop .45s cubic-bezier(.2,1.4,.4,1) both}
 .circle{stroke-dasharray:145;stroke-dashoffset:145;animation:draw .5s ease-out .05s forwards}
 .tick{stroke-dasharray:36;stroke-dashoffset:36;animation:draw .35s ease-out .45s forwards}
 .ring{opacity:0;animation:ring .7s ease-out .45s}
 .spark{opacity:0;animation:spark .7s ease-out .5s}
 @keyframes draw{to{stroke-dashoffset:0}}
 @keyframes pop{from{transform:scale(.6);opacity:0}to{transform:scale(1);opacity:1}}
 @keyframes fade{0%,78%{opacity:1}100%{opacity:0}}
 @keyframes ring{0%{opacity:.8;transform:scale(.85)}100%{opacity:0;transform:scale(1.7)}}
 @keyframes spark{0%{opacity:1;transform:translate(-50%,-50%) rotate(var(--a)) translateY(-26px)}100%{opacity:0;transform:translate(-50%,-50%) rotate(var(--a)) translateY(-54px) scale(.4)}}
 @media (prefers-reduced-motion:reduce){
  .card,.circle,.tick{animation:none}
  .circle,.tick{stroke-dashoffset:0}
  .ring,.spark{display:none}
 }
</style>
