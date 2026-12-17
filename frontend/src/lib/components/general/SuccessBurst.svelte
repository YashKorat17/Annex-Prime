<script lang="ts">
 import { success } from '$lib/success.svelte';
 // A tick that draws itself inside a ring, over the middle of the page for 1.6 seconds after a save, while small ribbons blow
 // out of it and drift down. It never takes a click (pointer-events-none), and screen readers hear its words once. With
 // reduced motion it only shows, with no ribbons.
 let shown=$state(0);let text=$state('');let timer:ReturnType<typeof setTimeout>|undefined;
 $effect(()=>{const n=success.n;if(!n)return;text=success.text;shown=n;clearTimeout(timer);timer=setTimeout(()=>shown=0,1600);return()=>clearTimeout(timer)});
 const colors=['#22c55e','#f59e0b','#0ea5e9','#f43f5e','#8b5cf6','#c99a2e','#14b8a6'];
 // Each play throws its own ribbons, all around the tick: an angle, a reach (flatter than it is wide, and lifted a little so
 // they rise before they fall), how far each then drifts down, a spin, a short delay, a colour and a shape (long or short).
 let ribbons=$derived(shown?Array.from({length:28},(_,i)=>{const a=i/28*Math.PI*2+Math.random()*.4,reach=70+Math.random()*90;
  return {x:Math.round(Math.cos(a)*reach),y:Math.round(Math.sin(a)*reach*.7-40),fall:Math.round(60+Math.random()*90),spin:Math.round((Math.random()<.5?-1:1)*(360+Math.random()*540)),delay:(Math.random()*.15).toFixed(2),color:colors[i%colors.length],short:i%3===0}}):[]);
</script>

{#if shown}{#key shown}
<div class="burst pointer-events-none fixed inset-0 z-[100] grid place-items-center no-print" role="status" aria-live="polite">
 <div class="relative">
  <div class="card grid justify-items-center gap-2 rounded-2xl border bg-background px-8 py-6 shadow-lg">
   <div class="relative size-16 text-green-600">
    <span class="ring absolute inset-0 rounded-full border-4 border-green-500"></span>
    <svg viewBox="0 0 52 52" class="relative size-16" aria-hidden="true"><circle class="circle" cx="26" cy="26" r="23" fill="none" stroke="currentColor" stroke-width="3"/><path class="tick" fill="none" stroke="currentColor" stroke-width="4" stroke-linecap="round" stroke-linejoin="round" d="M15 27l7 7 15-16"/></svg>
   </div>
   <span class="text-sm font-semibold">{text}</span>
  </div>
  <div class="ribbons absolute top-[42%] left-1/2" aria-hidden="true">
   {#each ribbons as r, i (i)}<span class={['ribbon', r.short && 'short']} style:--x={`${r.x}px`} style:--y={`${r.y}px`} style:--f={`${r.fall}px`} style:--s={`${r.spin}deg`} style:--d={`${r.delay}s`} style:--c={r.color}></span>{/each}
  </div>
 </div>
</div>
{/key}{/if}

<style>
 .burst{animation:fade 1.6s ease forwards}
 .card{animation:pop .45s cubic-bezier(.2,1.4,.4,1) both}
 .circle{stroke-dasharray:145;stroke-dashoffset:145;animation:draw .5s ease-out .05s forwards}
 .tick{stroke-dasharray:36;stroke-dashoffset:36;animation:draw .35s ease-out .45s forwards}
 .ring{opacity:0;animation:ring .7s ease-out .45s}
 /* A ribbon flies out fast, slows, then drifts down turning over and over, as paper does, and fades before it lands. */
 .ribbon{position:absolute;top:0;left:0;width:5px;height:13px;border-radius:1px;background:var(--c);opacity:0;animation:blow 1.3s cubic-bezier(.12,.75,.3,1) calc(.4s + var(--d)) forwards}
 .ribbon.short{width:8px;height:6px}
 @keyframes draw{to{stroke-dashoffset:0}}
 @keyframes pop{from{transform:scale(.6);opacity:0}to{transform:scale(1);opacity:1}}
 @keyframes fade{0%,82%{opacity:1}100%{opacity:0}}
 @keyframes ring{0%{opacity:.8;transform:scale(.85)}100%{opacity:0;transform:scale(1.7)}}
 @keyframes blow{
  0%{opacity:1;transform:translate(-50%,-50%) scale(.4)}
  40%{opacity:1;transform:translate(calc(-50% + var(--x)),calc(-50% + var(--y))) rotate(calc(var(--s) * .4)) rotateX(160deg)}
  100%{opacity:0;transform:translate(calc(-50% + var(--x) * 1.15),calc(-50% + var(--y) + var(--f))) rotate(var(--s)) rotateX(560deg)}
 }
 @media (prefers-reduced-motion:reduce){
  .card,.circle,.tick{animation:none}
  .circle,.tick{stroke-dashoffset:0}
  .ring,.ribbons{display:none}
 }
</style>
