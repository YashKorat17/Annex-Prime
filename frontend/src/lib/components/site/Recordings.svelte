<script lang="ts">
 import { tick } from 'svelte';
 import { Lock, ReceiptText, Wallet } from '@lucide/svelte';
 import { seen, reducedMotion } from './motion';
 import billSmall from './video/bill-960.mp4?url';
 import billLarge from './video/bill-1440.mp4?url';
 import billWebm from './video/bill-1440.webm?url';
 import billPoster from './video/bill-poster.webp?url';
 import paySmall from './video/pay-960.mp4?url';
 import payLarge from './video/pay-1440.mp4?url';
 import payWebm from './video/pay-1440.webm?url';
 import payPoster from './video/pay-poster.webp?url';
 // Screen recordings of AnnexOne, in real time and without cuts, signed in to the made-up sample company the screenshots
 // use (screens.ts): a bill being made, then a payment being taken. The pointer and the keys pressed are drawn on the
 // recordings. The shown one plays, muted, while it is in view, and stops when it leaves; when it ends the other one
 // follows. Once someone plays or pauses it themselves, starting and stopping is left to them. With reduced motion it
 // waits to be played. Phones get the 960-pixel files; a browser without H.264 gets the WebM.
 const clips = [
  { name: 'Make a bill', icon: ReceiptText, length: '0:43', path: 'one.anxme.in/invoices', small: billSmall, large: billLarge, webm: billWebm, poster: billPoster,
    about: "A real recording of AnnexOne, 43 seconds, nothing cut or sped up: Joshi Jewellers picked by name, three gold lines entered by weight, purity and wastage while each line's fine and the customer's balance work themselves out, the rate filled from the last sale, then the bill saved with Alt+S and opened." },
  { name: 'Take a payment', icon: Wallet, length: '0:28', path: 'one.anxme.in/payments', small: paySmall, large: payLarge, webm: payWebm, poster: payPoster,
    about: 'A real recording of AnnexOne, 28 seconds, nothing cut or sped up: Kothari Jewels picked with F4, 15.240 g of old gold at 99.5% taken as fine, the 2.572 g of fine still owed cut at ₹7,640 a gram, and the rupee balance that leaves paid by UPI. Both balances show nil before the payment is saved with Alt+S.' },
 ];
 let at = $state(0);
 let clip = $derived(clips[at]);
 let video = $state<HTMLVideoElement>();
 let played = $state(0);
 let inView = false, byHand = false, ours = false, switching = false;
 function play() {
  if (!video || reducedMotion()) return;
  ours = true; void video.play().catch(() => { ours = false; });
 }
 function live(on: boolean) {
  inView = on;
  if (!video || byHand) return;
  if (on) { if (video.paused) play(); }
  else if (!video.paused) { ours = true; video.pause(); }
 }
 // A play or pause the page did not start is the viewer's own. Ending, and changing clips, are not.
 const own = () => { if (switching || video?.ended) return; if (ours) ours = false; else byHand = true; };
 async function show(i: number, start: boolean) {
  if (!video) return;
  switching = true; at = i; played = 0;
  await tick(); video.load();
  if (start) play();
  setTimeout(() => { switching = false; });
 }
 // A clip that ends hands over to the other one, if the viewer is still here.
 const ended = () => show((at + 1) % clips.length, inView || byHand);
</script>

<figure class="grid gap-3" {@attach seen(live)}>
 <div class="grid grid-cols-2 gap-2 sm:flex sm:flex-wrap" role="group" aria-label="Recordings">
  {#each clips as c, i (c.name)}
   <button type="button" aria-pressed={at === i} onclick={() => { if (at !== i) void show(i, true); }}
    class={['relative flex items-center justify-center gap-1.5 overflow-hidden rounded-full border px-2 py-2 text-[13px] font-medium whitespace-nowrap transition-colors sm:gap-2 sm:px-4 sm:text-sm', at === i ? 'border-neutral-900 bg-neutral-900 text-white' : 'bg-white hover:bg-neutral-50']}>
    <c.icon class="size-4"/>{c.name}<span class={['tabular-nums', at === i ? 'text-white/60' : 'text-muted-foreground']}>{c.length}</span>
    {#if at === i}<span class="absolute inset-x-0 bottom-0 h-0.5 origin-left bg-[#e6c56c] transition-transform duration-300 ease-linear" style:transform={`scaleX(${played})`} aria-hidden="true"></span>{/if}
   </button>
  {/each}
 </div>
 <div class="overflow-hidden rounded-[10px] border border-black/10 bg-white shadow-[0_40px_80px_-30px_rgba(0,0,0,.45)] sm:rounded-[14px]">
  <div class="flex h-6 items-center gap-2 border-b border-black/[.07] bg-neutral-50 px-2.5 sm:h-9 sm:gap-3 sm:px-4" aria-hidden="true">
   <span class="flex gap-1 sm:gap-1.5"><span class="size-1.5 rounded-full bg-[#ff5f57] sm:size-2.5"></span><span class="size-1.5 rounded-full bg-[#febc2e] sm:size-2.5"></span><span class="size-1.5 rounded-full bg-[#28c840] sm:size-2.5"></span></span>
   <span class="mx-auto flex h-4 w-1/2 max-w-[26rem] items-center justify-center gap-1 truncate rounded bg-white text-[8px] text-neutral-500 ring-1 ring-black/[.06] sm:h-6 sm:text-xs"><Lock class="size-2 shrink-0 sm:size-3"/>{clip.path}</span>
   <span class="w-6 sm:w-12"></span>
  </div>
  <!-- The recordings have no sound or speech, so no captions track; the caption below says what happens. -->
  <!-- svelte-ignore a11y_media_has_caption -->
  <video bind:this={video} poster={clip.poster} muted playsinline controls preload="metadata" width="1440" height="900" class="block aspect-[1440/900] h-auto w-full bg-white" aria-label={clip.name} aria-describedby="recording-about"
   onplay={own} onpause={own} onended={ended} ontimeupdate={() => { if (video?.duration) played = video.currentTime / video.duration; }}>
   <source src={clip.small} type="video/mp4" media="(max-width: 720px)"/>
   <source src={clip.large} type="video/mp4"/>
   <!-- For browsers without H.264 (some Linux builds): the same recording in VP9. -->
   <source src={clip.webm} type="video/webm"/>
  </video>
 </div>
 <figcaption id="recording-about" class="text-sm text-muted-foreground">{clip.about} The company and figures are samples; the pointer and keys are drawn on the recording.</figcaption>
</figure>
