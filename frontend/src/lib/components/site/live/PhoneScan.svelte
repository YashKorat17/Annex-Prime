<script lang="ts">
 import { Check, Flashlight, QrCode, ScanLine, X } from '@lucide/svelte';
 // A phone as AnnexOne's scanner: the camera finds a rack's QR code, beeps, and the rack opens with what sits on it. While
 // playing, the scan line sweeps and the found card comes up, over and over. Drawn at 300 × 620, inside Scaled.
 let { playing = true }: { playing?: boolean } = $props();
</script>

<div class={['relative size-full overflow-hidden rounded-[44px] border-[10px] border-neutral-900 bg-neutral-900 text-[13px] shadow-[0_40px_80px_-24px_rgba(0,0,0,.6)]', playing ? 'play' : '']}>
 <div class="absolute top-2 left-1/2 z-20 h-6 w-24 -translate-x-1/2 rounded-full bg-black"></div>
 <!-- The camera's view: a dim counter, a tray and the rack's QR code. -->
 <div class="absolute inset-0 bg-[radial-gradient(120%_70%_at_50%_35%,#5b5242_0%,#2b2721_55%,#141210_100%)]">
  <div class="absolute top-[150px] left-1/2 h-[170px] w-[210px] -translate-x-1/2 rotate-[-4deg] rounded-xl bg-[#e9e2d0] shadow-2xl">
   <div class="absolute top-4 left-4 grid size-[86px] grid-cols-6 grid-rows-6 gap-[2px] bg-white p-1.5">{#each Array(36) as _, i (i)}<span class={(i * 7 + (i % 5)) % 3 === 0 || [0, 1, 6, 7, 4, 5, 10, 11, 24, 25, 30, 31].includes(i) ? 'bg-black' : ''}></span>{/each}</div>
   <b class="absolute top-5 right-4 text-right text-[22px] leading-none text-neutral-800">B-2</b>
   <span class="absolute right-4 bottom-4 text-[10px] text-neutral-600">Pendants · tray 2</span>
  </div>
 </div>
 <div class="absolute inset-x-0 top-0 z-10 flex items-center justify-between px-5 pt-10 text-white"><X class="size-5"/><span class="font-medium">Scanner</span><Flashlight class="size-5"/></div>
 <!-- The target and the sweeping line. -->
 <div class="target absolute top-[130px] left-1/2 z-10 size-[190px] -translate-x-1/2">
  <span class="absolute top-0 left-0 size-8 rounded-tl-2xl border-t-4 border-l-4 border-[#e6c56c]"></span><span class="absolute top-0 right-0 size-8 rounded-tr-2xl border-t-4 border-r-4 border-[#e6c56c]"></span>
  <span class="absolute bottom-0 left-0 size-8 rounded-bl-2xl border-b-4 border-l-4 border-[#e6c56c]"></span><span class="absolute right-0 bottom-0 size-8 rounded-br-2xl border-r-4 border-b-4 border-[#e6c56c]"></span>
  <span class="sweep absolute inset-x-3 top-2 h-0.5 rounded-full bg-[#e6c56c] shadow-[0_0_16px_4px_rgba(230,197,108,.7)]"></span>
 </div>
 <p class="absolute inset-x-0 top-[340px] z-10 flex items-center justify-center gap-1.5 text-[12px] text-white/80"><ScanLine class="size-4"/>Point at a rack or product QR code</p>
 <!-- What the scan found. -->
 <div class="found absolute inset-x-3 bottom-3 z-10 grid gap-2.5 rounded-[26px] bg-white p-4">
  <span class="flex items-center gap-2"><span class="grid size-8 place-items-center rounded-full bg-emerald-600 text-white"><Check class="size-4"/></span><span><b class="block">Rack B-2 · Pendants</b><span class="text-[11px] text-neutral-500">Beep · found in 0.4 s</span></span><QrCode class="ml-auto size-4 text-neutral-400"/></span>
  <div class="grid grid-cols-2 gap-2 text-[12px]"><span class="rounded-xl bg-neutral-100 p-2.5"><span class="block text-neutral-500">On the rack</span><b class="tabular-nums">38.600 g</b></span><span class="rounded-xl bg-neutral-100 p-2.5"><span class="block text-neutral-500">Touches</span><b class="tabular-nums">75.00 · 91.60</b></span></div>
  <span class="flex h-10 items-center justify-center rounded-xl bg-black font-medium text-white">Add stock</span>
 </div>
</div>

<style>
 .found { transform: translateY(105%); }
 .play .sweep { animation: sweep 1.4s ease-in-out infinite alternate; }
 .play .found { animation: found 5s cubic-bezier(.2,.8,.2,1) 1s infinite both; }
 .play .target { animation: lock 5s ease 1s infinite both; }
 @keyframes sweep { to { transform: translateY(176px); } }
 @keyframes found { 0%, 34% { transform: translateY(105%); } 42%, 88% { transform: none; } 96%, 100% { transform: translateY(105%); } }
 @keyframes lock { 0%, 30% { transform: translateX(-50%) scale(1); } 36% { transform: translateX(-50%) scale(.92); } 42%, 100% { transform: translateX(-50%) scale(1); } }
 @media (prefers-reduced-motion: reduce) { .found { transform: none; } .play .sweep, .play .found, .play .target { animation: none; } }
</style>
