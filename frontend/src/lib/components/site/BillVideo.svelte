<script lang="ts">
 import { Lock } from '@lucide/svelte';
 import { seen, reducedMotion } from './motion';
 import small from './video/bill-960.mp4?url';
 import large from './video/bill-1440.mp4?url';
 import webm from './video/bill-1440.webm?url';
 import poster from './video/bill-poster.webp?url';
 // A screen recording of a bill made in AnnexOne, in real time and without cuts, signed in to the made-up sample company
 // the screenshots use (screens.ts). The pointer and the keys pressed are drawn on the recording. It plays, muted, while it
 // is in view, and stops when it leaves; once someone plays or pauses it themselves, that is left to them. With reduced
 // motion it waits to be played. Phones get the 960-pixel file; a browser without H.264 gets the WebM.
 let video = $state<HTMLVideoElement>();
 let byHand = false, ours = false;
 function inView(on: boolean) {
  if (!video || byHand) return;
  if (on && !reducedMotion()) { if (video.paused) { ours = true; void video.play().catch(() => { ours = false; }); } }
  else if (!video.paused) { ours = true; video.pause(); }
 }
 // A play or pause the page did not start is the viewer's own.
 const own = () => { if (ours) ours = false; else byHand = true; };
</script>

<figure class="grid gap-3" use:seen={inView}>
 <div class="overflow-hidden rounded-[10px] border border-black/10 bg-white shadow-[0_40px_80px_-30px_rgba(0,0,0,.45)] sm:rounded-[14px]">
  <div class="flex h-6 items-center gap-2 border-b border-black/[.07] bg-neutral-50 px-2.5 sm:h-9 sm:gap-3 sm:px-4" aria-hidden="true">
   <span class="flex gap-1 sm:gap-1.5"><span class="size-1.5 rounded-full bg-[#ff5f57] sm:size-2.5"></span><span class="size-1.5 rounded-full bg-[#febc2e] sm:size-2.5"></span><span class="size-1.5 rounded-full bg-[#28c840] sm:size-2.5"></span></span>
   <span class="mx-auto flex h-4 w-1/2 max-w-[26rem] items-center justify-center gap-1 truncate rounded bg-white text-[8px] text-neutral-500 ring-1 ring-black/[.06] sm:h-6 sm:text-xs"><Lock class="size-2 shrink-0 sm:size-3"/>one.anxme.in/invoices</span>
   <span class="w-6 sm:w-12"></span>
  </div>
  <!-- The recording has no sound or speech, so no captions track; the caption below says what happens. -->
  <!-- svelte-ignore a11y_media_has_caption -->
  <video bind:this={video} {poster} muted playsinline loop controls preload="metadata" width="1440" height="900" class="block aspect-[1440/900] h-auto w-full bg-white" aria-describedby="bill-video-about" onplay={own} onpause={own}>
   <source src={small} type="video/mp4" media="(max-width: 720px)"/>
   <source src={large} type="video/mp4"/>
   <!-- For browsers without H.264 (some Linux builds): the same recording in VP9. -->
   <source src={webm} type="video/webm"/>
  </video>
 </div>
 <figcaption id="bill-video-about" class="text-sm text-muted-foreground">A real recording of AnnexOne, 43 seconds, nothing cut or sped up: Joshi Jewellers picked by name, three gold lines entered by weight, touch and wastage while each line's fine and the customer's balance work themselves out, the rate filled from the last sale, then the bill saved with Alt+S and opened. The company and figures are samples; the pointer and keys are drawn on the recording.</figcaption>
</figure>
