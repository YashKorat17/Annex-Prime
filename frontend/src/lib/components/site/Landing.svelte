<script lang="ts">
 import { onMount } from 'svelte';
 import { Bell, Boxes, Coins, Gem, Hammer, History, KeyRound, LifeBuoy, Link2, MonitorDown, Network, Package, Pause, Play, Printer, QrCode, ReceiptText, Scale, ScanLine, ShieldCheck, Smartphone, Sparkles, Store, Users, Wallet, Warehouse, Building2, Scissors, ChartColumn } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { scrolled, pointer, seen, reducedMotion } from './motion';
 import Shot from './Shot.svelte';
 import Phone from './Phone.svelte';
 import Recordings from './Recordings.svelte';
 import { shot, type ShotName } from './screens';
 // The home page of the public site. Its screens are screenshots of AnnexOne itself (screens.ts, a made-up sample company):
 // the overview rises flat as the page scrolls, the film plays a bill from the counter to the printer frame by frame, and the
 // story pins the screen while the counter, the stock room and the workshop pass by. The hero's background moves in layers
 // with the scroll and the pointer (motion.ts). With reduced motion everything stands still, and the film plays only when asked.

 let still = $state(false);
 onMount(() => { still = reducedMotion(); });

 // The hero's floating tiles: an icon each, where it sits (% of the hero), how deep (moves more with the scroll and the
 // pointer), its tilt and what its icon does.
 // m: where it sits on a phone, in the band above the headline; without one it stays off phones, clear of the text.
 const floaters: { icon: typeof Coins; x: number; y: number; d: number; r: number; fx: string; label: string; m?: [number, number] }[] = [
  { icon: Coins, x: 58, y: 9, d: 1.2, r: -8, fx: 'spin', label: 'Fine', m: [4, 2.2] },
  { icon: Scale, x: 84, y: 6, d: 0.6, r: 6, fx: 'tilt', label: '25.340 g', m: [64, 1.6] },
  { icon: ReceiptText, x: 87, y: 30, d: 1.5, r: -5, fx: 'bob', label: 'GST bill' },
  { icon: QrCode, x: 69, y: 25, d: 0.8, r: 10, fx: 'scan', label: 'Rack B-2', m: [33, 4.2] },
  { icon: Printer, x: 3, y: 50, d: 1.3, r: -10, fx: 'print', label: 'Instant Print' },
  { icon: Gem, x: 49, y: 31, d: 0.45, r: 12, fx: 'shine', label: '91.60%' },
  { icon: Wallet, x: 88, y: 55, d: 1.1, r: 8, fx: 'bob', label: 'Fine cut' },
  { icon: ShieldCheck, x: 2, y: 21, d: 0.7, r: 6, fx: 'pulse', label: 'M-Pin' },
  { icon: Warehouse, x: 76, y: 45, d: 0.35, r: -6, fx: 'bob', label: '14 racks' },
 ];

 // The film: four scenes at the counter, each a few screenshots of the app shown in turn, slowly zooming to what matters
 // (focus, as parts of the width and height). It plays when it comes into view (not with reduced motion) and stops when it
 // leaves; the chapters jump to a scene.
 type Frame = { name: ShotName; path: string; note: string; focus: [number, number] };
 const perFrame = 3; // seconds
 const raw: { key: string; title: string; about: string; frames: Frame[] }[] = [
  { key: 'bill', title: 'Make the bill', about: 'Customer with F4, products with F2, then weight, touch and wastage: each line’s fine and the customer’s balance work themselves out.', frames: [
   { name: 'bill-1', path: 'invoices/new', note: 'Joshi Jewellers picked; the second line typed in', focus: [0.25, 0.75] },
   { name: 'bill-2', path: 'invoices/new', note: 'Three lines: 57.853 g of fine and ₹27,489', focus: [0.45, 0.6] },
   { name: 'bill-3', path: 'invoices/inv-2efe73f6', note: 'Saved: the stock and the customer’s balance moved', focus: [0.55, 0.8] },
  ] },
  { key: 'pay', title: 'Take the payment', about: 'Cash by UPI and fine gold by weight and purity, on one payment. The rupee and the fine balance both come down.', frames: [
   { name: 'pay-1', path: 'payments/new/inv-2efe73f6', note: '₹27,489 by UPI and 58.140 g of gold at 99.5%', focus: [0.5, 0.75] },
   { name: 'pay-2', path: 'customers/joshi-jewellers', note: 'The customer’s page: balance, credit score and dues', focus: [0.6, 0.5] },
  ] },
  { key: 'stock', title: 'Check the stock', about: 'Racks by weight at every touch, a product’s stock and the racks that hold it, and low stock ranked by what runs out first.', frames: [
   { name: 'stock-1', path: 'racks', note: 'Every rack with what sits on it, by touch and weight', focus: [0.5, 0.3] },
   { name: 'stock-2', path: 'products/chain-22k', note: 'Chain 22k: its stock at each touch and its racks', focus: [0.6, 0.8] },
   { name: 'stock-3', path: 'products?tab=low', note: 'Low stock, the most urgent first, with an order to the vendor', focus: [0.4, 0.35] },
  ] },
  { key: 'print', title: 'Print it', about: 'Print, Instant Print through AnnexOne Desktop, or save the PDF, with the logo sized under Settings → Business.', frames: [
   { name: 'print-1', path: 'invoices/inv-2efe73f6', note: 'Print, Instant Print or Save PDF', focus: [0.25, 0.85] },
   { name: 'invoice-pdf', path: 'invoices/inv-2efe73f6', note: 'The bill as it prints', focus: [0.5, 0.2] },
   { name: 'print-2', path: 'settings?tab=business', note: 'The logo, sized for every printout', focus: [0.45, 0.65] },
  ] },
 ];
 const scenes = raw.map(x => ({ ...x, seconds: x.frames.length * perFrame }));
 const frames = scenes.flatMap(x => x.frames);
 const total = scenes.reduce((s, x) => s + x.seconds, 0);
 let clock = $state(0); // seconds into the film
 let playing = $state(false);
 let inView = false;
 let asked = false; // played or paused by hand: coming into view does not change it
 let started = false; // the first play starts from the beginning
 let scene = $derived.by(() => { let at = clock; for (let i = 0; i < scenes.length; i++) { if (at < scenes[i].seconds || i === scenes.length - 1) return { i, t: Math.min(1, at / scenes[i].seconds) }; at -= scenes[i].seconds; } return { i: 0, t: 0 }; });
 const startOf = (i: number) => scenes.slice(0, i).reduce((s, x) => s + x.seconds, 0);
 let frame = 0, lastAt = 0;
 function tick(now: number) {
  const dt = Math.min(0.1, (now - lastAt) / 1000); lastAt = now;
  clock = (clock + dt) % total;
  frame = requestAnimationFrame(tick);
 }
 $effect(() => {
  if (!playing) return;
  lastAt = performance.now(); frame = requestAnimationFrame(tick);
  return () => cancelAnimationFrame(frame);
 });
 function filmInView(on: boolean) { inView = on; if (on && !started && !asked && !still) { started = true; clock = 0; } if (!asked && !still) playing = on; else if (!on) playing = false; }
 function toggle() { asked = true; if (!started) { started = true; clock = 0; } playing = !playing; }
 function chapter(i: number) { asked = true; started = true; clock = startOf(i) + (still ? scenes[i].seconds - 0.001 : 0); playing = !still && inView; }
 const time = (s: number) => `0:${String(Math.floor(s)).padStart(2, '0')}`;
 // The frame on screen, across all scenes, and how far through it the film is (0–1), which drives its slow zoom.
 let at = $derived(Math.min(frames.length - 1, Math.floor(clock / perFrame)));
 let k = $derived(Math.min(1, clock / perFrame - at));
 // Shown at its end before it first plays, so the screen is never empty.
 onMount(() => { clock = startOf(0) + scenes[0].seconds * 0.999; });

 // The story: the screen stays while the counter, the stock room and the workshop pass beside it; f runs from 0 to the last
 // step as the section scrolls, and each screen's own clock follows the scroll within its step.
 const areas: { title: string; lead: string; icon: typeof Coins; items: string[] }[] = [
  { title: 'The counter', icon: ReceiptText, lead: 'Bills the way your customers settle them.', items: [
   'Wholesale invoices, retail invoices with the payment taken on the bill, estimates and orders',
   'Payments in cash, UPI or bank, and for gold and silver in fine metal or as a fine cut at the day’s rate',
   'GST worked out per line: CGST and SGST inside your state, IGST outside it',
   'Each customer’s and vendor’s ledger, in rupees and in fine metal, with a statement to print or share',
  ] },
  { title: 'The stock room', icon: Warehouse, lead: 'Stock by product, rack and, for metal, by touch.', items: [
   'Products with their stock by weight or pieces, and racks that show what sits on each tray',
   'Range groups such as Chain 40–50%, nested inside each other, each with its own minimum',
   'A low stock list ranked by how soon each product runs out, and an order to your vendor from the same list',
   'A metal stock book for gold, silver and any other metal you add',
  ] },
  { title: 'The workshop', icon: Hammer, lead: 'Material given out, work brought back, and what each worker is owed.', items: [
   'Works paid by net weight, by pieces, by both, or by the difference given and returned, from your own templates',
   'Processes such as wax, casting and setting, run as jobs for your customers',
   'Return dates learnt from past work, with a notice when a job runs late',
   'Pay slips and statements for every employee, and settlements that close an account cleanly',
  ] },
 ];
 let f = $state(0);
 const storyAt = (_p: number, q: number) => { f = Math.min(areas.length - 1, Math.max(0, q * areas.length - 0.5)); };
 let active = $derived(Math.round(f));
 const storyShots: [ShotName, string, string][] = [['invoices', 'invoices', 'The invoices list: each bill’s fine, amount, the balance before and after, and whether it is paid'], ['stock-1', 'racks', 'Racks: what sits on each, by product, touch and weight'], ['works', 'works', 'Works: metal given to karigars and brought back, late work first']];

 // The marquee: what the books keep, in two rows that run opposite ways.
 const rowA: [typeof Coins, string][] = [[ReceiptText, 'GST invoices'], [Coins, 'Fine on every line'], [Scale, 'Touch and wastage'], [QrCode, 'Racks with QR codes'], [Hammer, 'Karigar work'], [Boxes, 'Metal stock book'], [Scissors, 'Fine cut at the day’s rate'], [Bell, 'Low stock alerts']];
 const rowB: [typeof Coins, string][] = [[Network, 'Bills between companies'], [Store, 'Your own online shop'], [KeyRound, 'An M-Pin on each device'], [Printer, 'Instant Print'], [Smartphone, 'Phone as a scanner'], [Sparkles, 'Insights on what sells'], [Users, 'Team roles'], [ChartColumn, 'Statements in rupees and fine']];

 // Who it is for: any trade on General, and gold and silver with everything a jeweller needs on top.
 const trades: { key: string; title: string; lead: string; items: string[] }[] = [
  { key: 'general', title: 'General trade', lead: 'Any goods, sold by piece or by weight.', items: ['GST invoices, estimates, orders and payments', 'Stock by product and rack, with low stock alerts', 'Customer and vendor ledgers with statements'] },
  { key: 'gold', title: 'Gold', lead: 'Jewellery and bullion, to the milligram.', items: ['Stock at every touch, and bills worked out in fine', 'Payments in cash, fine gold or a fine cut at the day’s rate', 'Karigar work by weight, pieces or difference'] },
  { key: 'silver', title: 'Silver', lead: 'Ornaments and articles, by gram or by kilo.', items: ['Rates a kilo or a gram, as your trade quotes them', 'Fine silver balances for every customer and vendor', 'Metal stock book of fine silver in and out'] },
 ];
 const more: [typeof Coins, string, string][] = [
  [Network, 'Annex Ecosystem', 'Invoices travel between companies on AnnexOne by username or GSTIN, and land in the buyer’s books.'],
  [Link2, 'Online links', 'A shopping link per customer or a whole shop on its own address, with live stock and web orders.'],
  [Sparkles, 'Insights', 'Forecasts of what will sell, what to reorder and from whom, and how each customer pays.'],
  [Building2, 'Companies', 'Up to five companies on one account, each with its own GSTIN and books, switched from the sidebar.'],
  [Users, 'Team', 'Roles for owners, admins, managers, accountants, staff and viewers, with every change in the activity log.'],
  [LifeBuoy, 'Customer care', 'Your customers report problems from a link; you answer them in one place.'],
 ];
 const safety: [typeof Coins, string, string][] = [
  [KeyRound, 'An M-Pin for each device', 'Set in Settings → Devices and safety, tied to a key that never leaves that browser, so a copied M-Pin is no use elsewhere.'],
  [Smartphone, 'A main device, confirmed by email', 'It can sign the account out of every other device, and sees each device that is signed in.'],
  [ShieldCheck, 'Sign-ins checked for risk', 'Repeated wrong tries lock the client, and suspicious activity blocks the device until it is cleared.'],
  [History, 'Every change on record', 'The activity log shows who changed what and when, and each company’s data is kept apart from every other.'],
 ];

 // The fine calculator: what a bill line does with the weight, touch and wastage, and the amount at a rate of fine.
 let weight = $state<number | null>(25);
 let touch = $state<number | null>(84);
 let wastage = $state<number | null>(2);
 let rate = $state<number | null>(null);
 const num = (n: number | null) => (n == null || Number.isNaN(Number(n)) ? 0 : Number(n));
 let fine = $derived(num(weight) * (num(touch) + num(wastage)) / 100);
 let amount = $derived(fine * num(rate));
 const inr = new Intl.NumberFormat('en-IN', { style: 'currency', currency: 'INR', maximumFractionDigits: 0 });
 const g3 = (n: number) => n.toFixed(3);
 const p2 = (n: number) => n.toFixed(2);
</script>

<!-- Hero: the headline over a moving background, and the overview rising flat as the page scrolls. -->
<section class="hero relative isolate overflow-hidden" use:scrolled use:pointer>
 <div class="pointer-events-none absolute inset-0 -z-10" aria-hidden="true">
  <div class="dots absolute -inset-x-10 -top-20 -bottom-40"></div>
  <div class="orb gold absolute"></div>
  <div class="orb silver absolute"></div>
  <svg class="streaks absolute" viewBox="0 0 1200 400" fill="none">
   <defs><linearGradient id="hero-streak" x1="0" x2="1"><stop offset="0" stop-color="#b8902f" stop-opacity="0"/><stop offset=".3" stop-color="#e6c56c"/><stop offset=".75" stop-color="#e6c56c" stop-opacity=".7"/><stop offset="1" stop-color="#b8902f" stop-opacity="0"/></linearGradient></defs>
   <path class="streak" style="--n:0" d="M-20 120 C 260 90, 620 130, 1220 70" stroke="url(#hero-streak)" stroke-width="10" stroke-linecap="round"/>
   <path class="streak" style="--n:1" d="M-20 190 C 300 165, 700 200, 1220 150" stroke="url(#hero-streak)" stroke-width="6" stroke-linecap="round" opacity=".6"/>
   <path class="streak" style="--n:2" d="M-20 250 C 340 236, 760 262, 1220 228" stroke="#c7cbd1" stroke-width="5" stroke-linecap="round" opacity=".55"/>
  </svg>
  {#each floaters as fl, i (i)}<div class="floater absolute" data-phone={fl.m ? '' : undefined} style:--x={`${fl.x}%`} style:--y={`${fl.y}%`} style:--sx={`${fl.m?.[0] ?? 0}%`} style:--sy={`${fl.m?.[1] ?? 0}%`} style:--d={fl.d} style:--r={`${fl.r}deg`} style:--i={i}>
   <div class="bob flex items-center gap-2 rounded-2xl border border-black/[.07] bg-white/90 py-2 pr-3.5 pl-2 shadow-[0_18px_40px_-18px_rgba(0,0,0,.35)] backdrop-blur">
    <span class={['fx grid size-9 place-items-center rounded-xl', i % 3 === 0 ? 'bg-black text-[#e6c56c]' : 'bg-[#fbf6e6] text-black']} data-fx={fl.fx}><fl.icon class="size-5"/></span>
    <span class="text-xs font-medium whitespace-nowrap tabular-nums">{fl.label}</span>
   </div>
  </div>{/each}
 </div>

 <div class="mx-auto grid max-w-6xl gap-7 px-4 pt-28 sm:px-6 md:pt-16 lg:pt-24">
  <div class="intro grid max-w-2xl gap-6">
   <h1 class="text-[2.7rem] leading-[1.02] font-semibold tracking-[-0.04em] text-balance sm:text-[4.4rem]">Your books, kept right to the last gram.</h1>
   <p class="max-w-[36rem] text-lg leading-relaxed text-pretty text-muted-foreground">Billing, stock, payments and the workshop for jewellers, bullion dealers and any trade. Gold and silver get touch, fine and the day’s rate on every line; the counter PC, the owner’s phone and the printer at the back share one set of books.</p>
   <div class="flex flex-wrap gap-3">
    <Button href="/register" size="lg" class="h-12 px-6 text-base">Create your company</Button>
    <Button href="/login" size="lg" variant="outline" class="h-12 bg-white/70 px-6 text-base backdrop-blur">Sign in</Button>
   </div>
   <a href="/downloads" class="group inline-flex w-fit items-center gap-3 rounded-full border border-black/10 bg-white/80 py-1.5 pr-4 pl-1.5 text-sm backdrop-blur transition-colors hover:border-black/30">
    <span class="grid size-8 place-items-center rounded-full bg-black text-[#e6c56c]"><MonitorDown class="dl size-4"/></span>
    <span><b class="font-semibold">AnnexOne Desktop for Windows</b><span class="text-muted-foreground"> · download it, no sign-in needed</span></span>
   </a>
  </div>

  <!-- The overview, tilted back at first and flat once the page scrolls; the phone and the bill float in front at their own depths. -->
  <div class="stage relative mt-6 mb-10 sm:mt-10 lg:mb-20">
   <figure class="screen relative mx-auto">
    <Shot name="overview" path="" eager alt="AnnexOne's overview for a sample gold business: sales, what customers owe, fine gold in stock, recent invoices, orders due and low stock."/>
   </figure>
   <div class="phone absolute -right-1 bottom-[-8%] w-[19%] max-w-[200px] min-w-[84px] sm:right-[-2%]">
    <Phone name="phone-overview" eager sizes="200px" alt="The same overview on a phone, with the tab bar at the bottom."/>
   </div>
   <div class="slip absolute bottom-[6%] left-[-3%] hidden w-[17%] max-w-[190px] overflow-hidden rounded-xl bg-white shadow-[0_30px_60px_-25px_rgba(0,0,0,.5)] ring-1 ring-black/10 sm:block">
    <img src={shot('summary').src} srcset={shot('summary').srcset} sizes="190px" width="304" height="606" loading="eager" decoding="async" class="block h-auto w-full" alt="A bill's summary: net weight, fine gold, the total and the customer's balance before and after."/>
   </div>
  </div>
 </div>
</section>

<!-- What the books keep, running past in two rows. -->
<section class="marquee border-y bg-[#fafafa] py-5" aria-label="What AnnexOne keeps" use:scrolled>
 {#each [rowA, rowB] as row, r (r)}<div class={['overflow-hidden', r && 'mt-3']}>
  <div class={['track flex w-max gap-3', r ? 'reverse' : '']}>
   {#each [0, 1] as copy (copy)}{#each row as [Icon, label] (label)}<span class="flex items-center gap-2 rounded-full border bg-white px-4 py-2 text-sm whitespace-nowrap" aria-hidden={copy ? 'true' : undefined}><Icon class="size-4 text-[#b8902f]"/>{label}</span>{/each}{/each}
  </div>
 </div>{/each}
</section>

<!-- Real recordings: a bill being made, then a payment being taken, start to finish. -->
<section id="video" class="scroll-mt-16">
 <div class="mx-auto grid max-w-6xl gap-10 px-4 py-20 sm:px-6 lg:py-28">
  <div class="grid gap-4 lg:grid-cols-[1fr_1fr] lg:items-end">
   <h2 class="text-3xl font-semibold tracking-tight text-balance sm:text-5xl">Watch a bill made, then paid.</h2>
   <p class="max-w-md text-muted-foreground lg:justify-self-end">A gold bill from the invoices list to saved in under a minute, then a customer settling up in UPI, old gold and a fine cut, with the keyboard shortcuts a counter uses all day.</p>
  </div>
  <Recordings/>
 </div>
</section>

<!-- The film: a bill from the counter to the printer, played like a video. -->
<section id="film" class="scroll-mt-16 bg-black text-white" use:seen={filmInView}>
 <div class="mx-auto grid max-w-6xl gap-10 px-4 py-20 sm:px-6 lg:py-28">
  <div class="grid gap-4 lg:grid-cols-[1fr_1fr] lg:items-end">
   <h2 class="text-3xl font-semibold tracking-tight text-balance sm:text-5xl">A bill, from the counter to the printer.</h2>
   <p class="max-w-md text-white/65 lg:justify-self-end">Thirty seconds of a sale at a jeweller’s counter, made, paid, checked and printed in AnnexOne. Every screen is the app itself; every figure is the app’s own sum.</p>
  </div>
  <div class="grid gap-5">
   <div class="film overflow-hidden rounded-[10px] bg-neutral-900 ring-1 ring-white/10 sm:rounded-[14px]">
    <div class="flex h-6 items-center gap-2 border-b border-white/10 px-2.5 sm:h-9 sm:gap-3 sm:px-4" aria-hidden="true">
     <span class="flex gap-1 sm:gap-1.5"><span class="size-1.5 rounded-full bg-[#ff5f57] sm:size-2.5"></span><span class="size-1.5 rounded-full bg-[#febc2e] sm:size-2.5"></span><span class="size-1.5 rounded-full bg-[#28c840] sm:size-2.5"></span></span>
     <span class="mx-auto flex h-4 w-1/2 max-w-[26rem] items-center justify-center truncate rounded bg-white/10 text-[8px] text-white/70 sm:h-6 sm:text-xs">one.anxme.in/{frames[at].path}</span>
     <span class="w-6 sm:w-12"></span>
    </div>
    <div class="relative aspect-[1440/900] overflow-hidden bg-white">
     {#each frames as fr, n (fr.name)}{@const img = shot(fr.name)}<div class={['frame absolute inset-0', n === at && 'on']} style:--k={n < at ? 1 : n === at ? k : 0} style:--fx={fr.focus[0]} style:--fy={fr.focus[1]} aria-hidden={n !== at}>
      {#if fr.name === 'invoice-pdf'}<div class="grid size-full justify-items-center overflow-hidden bg-neutral-200 pt-[4%]"><img src={img.src} srcset={img.srcset} sizes="(min-width: 1200px) 520px, 45vw" width="1240" height="1753" loading="lazy" decoding="async" alt={n === at ? 'The saved bill as a PDF: the logo, business details, three lines with weight, touch, wastage and fine, totals and the party balance.' : ''} class="paper w-[46%] shadow-2xl"/></div>
      {:else}<img src={img.src} srcset={img.srcset} sizes="(min-width: 1200px) 1100px, 92vw" width="1440" height="900" loading="lazy" decoding="async" alt={n === at ? fr.note : ''} class="kb block size-full object-cover object-top"/>{/if}
     </div>{/each}
     {#key at}<p class="note absolute bottom-2 left-2 z-10 max-w-[80%] rounded-md bg-black/80 px-2 py-1 text-[11px] text-white backdrop-blur sm:bottom-4 sm:left-4 sm:px-3 sm:py-1.5 sm:text-sm" aria-live="off">{frames[at].note}</p>{/key}
    </div>
   </div>
   <div class="flex items-center gap-4">
    <button type="button" class="grid size-12 shrink-0 place-items-center rounded-full bg-white text-black transition-transform hover:scale-105 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#e6c56c]" aria-label={playing ? 'Pause the film' : 'Play the film'} onclick={toggle}>{#if playing}<Pause class="size-5"/>{:else}<Play class="size-5 translate-x-px"/>{/if}</button>
    <div class="grid flex-1 gap-1.5"><span class="text-sm font-medium">{scenes[scene.i].title}</span><span class="h-1 overflow-hidden rounded-full bg-white/15"><span class="block h-full rounded-full bg-white" style:width={`${(clock / total) * 100}%`}></span></span></div>
    <span class="text-sm text-white/60 tabular-nums" aria-hidden="true">{time(clock)} / {time(total)}</span>
   </div>
   <ol class="grid grid-cols-2 gap-2 sm:grid-cols-4 sm:gap-3" aria-label="Chapters">
    {#each scenes as s, i (s.key)}<li><button type="button" class={['grid w-full gap-2 rounded-xl p-3 text-left transition-colors', i === scene.i ? 'bg-white/10' : 'hover:bg-white/5']} aria-current={i === scene.i ? 'step' : undefined} onclick={() => chapter(i)}>
     <span class="h-1 overflow-hidden rounded-full bg-white/15"><span class="block h-full rounded-full bg-[#e6c56c]" style:width={`${(i < scene.i ? 1 : i === scene.i ? scene.t : 0) * 100}%`}></span></span>
     <span class="font-semibold">{s.title}</span>
     <span class="text-sm text-white/60 max-sm:hidden">{s.about}</span>
    </button></li>{/each}
   </ol>
   <p class="text-xs text-white/40">The company, customers and figures are samples.</p>
  </div>
 </div>
</section>

<!-- The story: the screen stays while the counter, the stock room and the workshop pass beside it. -->
<section id="features" class="story relative scroll-mt-16" style:--n={areas.length} use:scrolled={storyAt}>
 <div class="sticky top-16 mx-auto grid h-[calc(100svh-4rem)] max-w-6xl content-center gap-6 px-4 py-6 sm:px-6 lg:grid-cols-[0.8fr_1.2fr] lg:items-center lg:gap-12">
  <div class="grid gap-5">
   <h2 class="text-2xl font-semibold tracking-tight text-balance sm:text-4xl">One set of books for the counter, the stock room and the workshop.</h2>
   <ol class="relative grid gap-1 border-l border-black/10 pl-5">
    <span class="absolute top-0 -left-px w-0.5 bg-black transition-[height] duration-150" style:height={`${((f + 0.5) / areas.length) * 100}%`} aria-hidden="true"></span>
    {#each areas as a, i (a.title)}<li class={['step grid gap-1.5 py-2 transition-opacity duration-300', i === active ? 'opacity-100' : 'opacity-40']} aria-current={i === active ? 'step' : undefined}>
     <h3 class="flex items-center gap-2 text-lg font-semibold sm:text-xl"><a.icon class="size-5"/>{a.title}</h3>
     <p class="text-muted-foreground">{a.lead}</p>
     <ul class={['grid gap-1.5 overflow-hidden text-[15px] leading-relaxed transition-[max-height] duration-500', i === active ? 'max-h-80 max-lg:max-h-0' : 'max-h-0']}>
      {#each a.items as item (item)}<li class="grid grid-cols-[0.75rem_1fr] gap-2.5"><span class="mt-[0.6em] size-1.5 rounded-full bg-[#b8902f]"></span><span>{item}</span></li>{/each}
     </ul>
    </li>{/each}
   </ol>
  </div>
  <div class="deck relative">
   {#each storyShots as [name, path, alt], i (name)}{@const d = Math.max(-1.2, Math.min(1.2, f - i))}<div class="card absolute inset-x-0 top-0 origin-bottom" style:--d={d} style:z-index={10 - Math.round(Math.abs(d) * 4)} aria-hidden={i !== active}>
    <Shot {name} {path} alt={i === active ? alt : ''} sizes="(min-width: 1024px) 640px, 92vw"/>
   </div>{/each}
   <Shot name={storyShots[0][0]} alt="" class="invisible" sizes="(min-width: 1024px) 640px, 92vw"/>
  </div>
 </div>
</section>

<!-- Who it is for: any trade, and gold and silver first. -->
<section id="trades" class="scroll-mt-16 border-t" use:seen>
 <div class="mx-auto max-w-6xl px-4 py-20 sm:px-6">
  <h2 class="max-w-2xl text-3xl font-semibold tracking-tight text-balance sm:text-4xl">Choose what you trade in. The books follow.</h2>
  <p class="mt-4 max-w-2xl text-muted-foreground">Pick General, Gold or Silver when you register. Gold and silver open with touch, fine and metal rates ready; add more metals later in Settings.</p>
  <div class="mt-12 grid gap-4 md:grid-cols-3">
   {#each trades as t, i (t.key)}<div class="trade group relative grid content-start gap-3 overflow-hidden rounded-2xl border p-6" style:--i={i}>
    <span class={['metal grid size-14 place-items-center rounded-full', t.key]} aria-hidden="true">{#if t.key === 'general'}<Package class="size-6"/>{:else}<span class="text-sm font-bold">{t.key === 'gold' ? 'Au' : 'Ag'}</span>{/if}</span>
    <h3 class="text-xl font-semibold">{t.title}</h3>
    <p class="text-muted-foreground">{t.lead}</p>
    <ul class="grid gap-2 text-[15px] leading-relaxed">{#each t.items as item (item)}<li class="grid grid-cols-[0.75rem_1fr] gap-3"><span class="mt-[0.6em] size-1.5 rounded-full bg-black"></span><span>{item}</span></li>{/each}</ul>
   </div>{/each}
  </div>
 </div>
</section>

<!-- The fine calculator: the sum every bill line does. -->
<section id="fine" class="scroll-mt-16 border-t bg-[#fafafa]">
 <div class="mx-auto grid max-w-6xl gap-10 px-4 py-20 sm:px-6 lg:grid-cols-[1fr_1.1fr] lg:items-center">
  <div class="grid max-w-md content-start gap-4">
   <h2 class="text-3xl font-semibold tracking-tight sm:text-4xl">Work out the fine.</h2>
   <p class="text-muted-foreground">Every gold and silver line of an invoice, estimate or order does this sum: the net weight times touch plus wastage. Change the numbers to see it.</p>
   <p class="text-sm text-muted-foreground">Rates and GST come on top in the app, as your company sets them.</p>
  </div>
  <form class="grid gap-6 rounded-2xl border bg-white p-6 sm:p-8" onsubmit={e=>e.preventDefault()} aria-label="Fine calculator">
   <div class="grid gap-4 sm:grid-cols-3">
    <label class="grid gap-1.5"><span class="text-sm text-muted-foreground">Net weight (g)</span><input class="calc" type="number" inputmode="decimal" min="0" step="0.001" bind:value={weight}/></label>
    <label class="grid gap-1.5"><span class="text-sm text-muted-foreground">Touch (%)</span><input class="calc" type="number" inputmode="decimal" min="0" max="100" step="0.01" bind:value={touch}/></label>
    <label class="grid gap-1.5"><span class="text-sm text-muted-foreground">Wastage (%)</span><input class="calc" type="number" inputmode="decimal" min="0" step="0.01" bind:value={wastage}/></label>
   </div>
   <output class="grid gap-1 border-t pt-5" aria-live="polite">
    <span class="text-sm text-muted-foreground tabular-nums">{g3(num(weight))} g × ({p2(num(touch))}% + {p2(num(wastage))}%) ÷ 100</span>
    <span class="text-4xl font-semibold tracking-tight tabular-nums sm:text-5xl">{g3(fine)} g <span class="text-xl font-medium text-muted-foreground">fine</span></span>
   </output>
   <label class="grid max-w-56 gap-1.5"><span class="text-sm text-muted-foreground">Rate of fine (₹ a gram), if you like</span><input class="calc" type="number" inputmode="decimal" min="0" step="1" placeholder="e.g. 7600" bind:value={rate}/></label>
   {#if num(rate) > 0}<p class="text-lg tabular-nums">{inr.format(amount)} <span class="text-muted-foreground">before GST</span></p>{/if}
  </form>
 </div>
</section>

<!-- Where it runs: the PC, the phone and AnnexOne Desktop, each at its own depth. -->
<section class="devices relative overflow-hidden bg-black text-white" use:scrolled>
 <div class="mx-auto grid max-w-6xl gap-14 px-4 py-20 sm:px-6 lg:py-28">
  <div class="grid gap-4 lg:grid-cols-[1fr_1fr] lg:items-end">
   <h2 class="text-3xl font-semibold tracking-tight text-balance sm:text-5xl">From the counter to the printer at the back.</h2>
   <p class="max-w-md text-white/65 lg:justify-self-end">The same books open in any browser. A phone becomes a scanner, and one Windows PC prints everything without a print dialog.</p>
  </div>
  <div class="collage relative mx-auto mb-10 w-full max-w-5xl sm:mb-16" aria-hidden="true">
   <div class="layer pc relative w-[80%]"><Shot name="bill-2" path="invoices/new" dark alt="Billing on the counter PC: three lines of a gold bill with weight, touch, wastage, fine and the customer's balance." sizes="(min-width: 1200px) 820px, 80vw"/></div>
   <div class="layer win absolute right-[2%] bottom-[-10%] w-[30%]"><img src={shot('invoice-pdf').src} srcset={shot('invoice-pdf').srcset} sizes="(min-width: 1200px) 320px, 30vw" width="1240" height="1753" loading="lazy" decoding="async" class="block h-auto w-full rounded-sm shadow-[0_40px_80px_-20px_rgba(0,0,0,.8)]" alt="The same bill printed as a PDF, with the business's logo."/></div>
   <div class="layer ph absolute right-[34%] bottom-[-16%] w-[16%] min-w-[78px]"><Phone name="phone-rack" sizes="170px" alt="A rack on a phone: its weight, products and QR code."/></div>
  </div>
  <div class="mt-10 grid gap-8 sm:grid-cols-3 sm:gap-6">
   <div class="grid content-start gap-2"><h3 class="flex items-center gap-2 font-semibold"><Store class="size-4 text-[#e6c56c]"/>Counter PC</h3><p class="text-sm text-white/65">Keyboard shortcuts for billing: F2 for a product, F4 for the customer, Alt+S to save.</p></div>
   <div class="grid content-start gap-2"><h3 class="flex items-center gap-2 font-semibold"><ScanLine class="size-4 text-[#e6c56c]"/>Phone and tablet</h3><p class="text-sm text-white/65">Add it to the home screen, sign in with a 6-digit M-Pin, and scan rack and product QR codes with the camera.</p></div>
   <div class="grid content-start gap-2"><h3 class="flex items-center gap-2 font-semibold"><Printer class="size-4 text-[#e6c56c]"/>AnnexOne Desktop</h3><p class="text-sm text-white/65">AnnexOne as a Windows app: it prints bills, statements and tags as they are sent, and reads a weighing scale on a COM port.</p>
    <Button href="/downloads" class="mt-2 w-fit bg-[#e6c56c] text-black hover:bg-[#d9b55a]"><MonitorDown data-icon="inline-start"/>Download for Windows</Button><span class="text-xs text-white/50">Free to download. No sign-in needed.</span></div>
  </div>
 </div>
</section>

<!-- The rest of the workspace. -->
<section class="rest border-b" use:seen>
 <div class="mx-auto max-w-6xl px-4 py-20 sm:px-6">
  <h2 class="max-w-2xl text-3xl font-semibold tracking-tight sm:text-4xl">And the rest of the business around it.</h2>
  <dl class="mt-12 grid gap-x-12 gap-y-8 sm:grid-cols-2 lg:grid-cols-3">
   {#each more as [Icon, term, about], i (term)}<div class="more grid content-start gap-2 border-t pt-5" style:--i={i}><dt class="flex items-center gap-2.5 font-semibold"><span class="grid size-8 place-items-center rounded-lg bg-[#fbf6e6]"><Icon class="size-4"/></span>{term}</dt><dd class="text-muted-foreground">{about}</dd></div>{/each}
  </dl>
 </div>
</section>

<!-- Safety, said plainly; each icon draws itself as it comes into view. -->
<section class="safety" use:seen>
 <div class="mx-auto grid max-w-6xl gap-10 px-4 py-20 sm:px-6 lg:grid-cols-[1fr_1.2fr]">
  <h2 class="max-w-md text-3xl font-semibold tracking-tight sm:text-4xl">Your books stay yours, on devices you allow.</h2>
  <ul class="grid gap-6 text-[15px] leading-relaxed">
   {#each safety as [Icon, head, text], i (head)}<li class="grid grid-cols-[2.5rem_1fr] gap-4" style:--i={i}><span class="draw grid size-10 place-items-center rounded-full border"><Icon class="size-5"/></span><span class="grid gap-1"><strong class="font-semibold">{head}</strong><span class="text-muted-foreground">{text}</span></span></li>{/each}
  </ul>
 </div>
</section>

<section class="border-t bg-[#fafafa]">
 <div class="mx-auto flex max-w-6xl flex-wrap items-center justify-between gap-6 px-4 py-14 sm:px-6">
  <div class="grid gap-2"><h2 class="text-2xl font-semibold tracking-tight">Register your company with an email code.</h2><p class="text-muted-foreground">Then add customers and products, and make your first bill.</p></div>
  <div class="flex flex-wrap gap-3"><Button href="/register" size="lg">Create your company</Button><Button href="/downloads" size="lg" variant="outline"><MonitorDown data-icon="inline-start"/>AnnexOne Desktop</Button></div>
 </div>
</section>

<style>
 /* ---------- Hero: layers that move with the scroll (--e, 0 at the top) and the pointer (--mx, --my). ---------- */
 .hero { --e: 0; --mx: 0; --my: 0; }
 .dots { background-image: radial-gradient(rgba(0,0,0,.13) 1px, transparent 1.2px); background-size: 26px 26px; mask-image: radial-gradient(80% 60% at 60% 25%, #000 30%, transparent 75%); transform: translate3d(calc(var(--mx) * -8px), calc(var(--e) * 160px + var(--my) * -8px), 0); }
 .orb { border-radius: 9999px; filter: blur(60px); }
 .orb.gold { width: 46rem; height: 46rem; right: -14rem; top: -18rem; background: radial-gradient(circle, rgba(230,197,108,.55), rgba(230,197,108,0) 65%); transform: translate3d(calc(var(--mx) * 30px), calc(var(--e) * 320px + var(--my) * 24px), 0) scale(calc(1 + var(--e) * .35)); animation: breathe 9s ease-in-out infinite; }
 .orb.silver { width: 36rem; height: 36rem; left: -16rem; top: 22rem; background: radial-gradient(circle, rgba(199,203,209,.7), rgba(199,203,209,0) 65%); transform: translate3d(calc(var(--mx) * -24px), calc(var(--e) * -140px + var(--my) * -18px), 0) scale(calc(1 - var(--e) * .2)); animation: breathe 11s ease-in-out -4s infinite; }
 .streaks { left: -5%; width: 110%; top: 6rem; opacity: .75; transform: translate3d(calc(var(--mx) * 14px), calc(var(--e) * 220px), 0) rotate(-4deg); }
 .streak { stroke-dasharray: 1400; stroke-dashoffset: 1400; animation: rub 1.6s cubic-bezier(.3,.7,.2,1) calc(.25s + var(--n) * .25s) forwards; }
 .floater { --d: 1; left: var(--x); top: var(--y); transform: translate3d(calc(var(--mx) * var(--d) * 26px), calc(var(--my) * var(--d) * 20px + var(--e) * var(--d) * -420px), 0) rotate(calc(var(--r) + var(--e) * var(--d) * 50deg)) scale(calc(1 - var(--e) * .25)); opacity: calc(1 - var(--e) * 1.3); }
 @media (max-width: 767.98px) { .floater { left: var(--sx); top: var(--sy); } .floater:not([data-phone]) { display: none; } }
 .floater .bob { animation: enter .9s cubic-bezier(.2,.8,.2,1) calc(.5s + var(--i) * 90ms) both, bob calc(5s + var(--i) * .4s) ease-in-out calc(var(--i) * -.7s) infinite; }
 .fx[data-fx='spin'] :global(svg) { animation: spin 3.2s linear infinite; }
 .fx[data-fx='tilt'] :global(svg) { animation: tilt 2.4s ease-in-out infinite; transform-origin: 50% 20%; }
 .fx[data-fx='scan'] { position: relative; overflow: hidden; }
 .fx[data-fx='scan']::after { content: ''; position: absolute; inset-inline: 4px; top: 4px; height: 2px; border-radius: 2px; background: #b8902f; box-shadow: 0 0 8px 2px rgba(230,197,108,.8); animation: scanY 1.6s ease-in-out infinite alternate; }
 .fx[data-fx='print'] :global(svg) { animation: print 2s ease-in-out infinite; }
 .fx[data-fx='shine'] :global(svg) { animation: shine 2.8s ease-in-out infinite; }
 .fx[data-fx='pulse'] { animation: ring 2.4s ease-out infinite; }
 .dl { animation: drop 1.8s ease-in-out infinite; }
 .intro > :global(*) { animation: enter .8s cubic-bezier(.2,.8,.2,1) both; }
 .intro > :global(:nth-child(2)) { animation-delay: .08s; } .intro > :global(:nth-child(3)) { animation-delay: .16s; } .intro > :global(:nth-child(4)) { animation-delay: .24s; }
 /* The overview: tilted back 24° and a little small at the top, flat and full once the hero has scrolled a third. */
 .stage { --k: min(1, calc(var(--e) * 3.2)); perspective: 1800px; }
 .screen { transform-origin: 50% 0; transform: translateY(calc((1 - var(--k)) * 30px)) rotateX(calc((1 - var(--k)) * 24deg)) scale(calc(.9 + var(--k) * .1)); animation: lift 1.2s cubic-bezier(.2,.8,.2,1) .3s both; }
 .phone { transform: translate3d(calc(var(--mx) * 18px), calc(var(--e) * -260px + var(--my) * 12px), 0) rotate(calc(6deg - var(--k) * 6deg)) scale(calc(1.06 - var(--k) * .06)); animation: enter 1s cubic-bezier(.2,.8,.2,1) .8s both; }
 .slip { transform: translate3d(calc(var(--mx) * -14px), calc(var(--e) * -160px), 0) rotate(calc(-7deg + var(--k) * 4deg)); animation: enter 1s cubic-bezier(.2,.8,.2,1) 1s both; }
 @keyframes rub { to { stroke-dashoffset: 0; } }
 @keyframes breathe { 50% { scale: 1.08; } }
 @keyframes bob { 50% { translate: 0 -10px; } }
 @keyframes enter { from { opacity: 0; translate: 0 24px; scale: .94; } }
 @keyframes lift { from { opacity: 0; translate: 0 60px; } }
 @keyframes spin { to { transform: rotateY(360deg); } }
 @keyframes tilt { 0%, 100% { transform: rotate(-10deg); } 50% { transform: rotate(10deg); } }
 @keyframes scanY { to { top: calc(100% - 6px); } }
 @keyframes print { 0%, 100% { transform: translateY(0); } 40% { transform: translateY(-2px); } 60% { transform: translateY(2px); } }
 @keyframes shine { 0%, 100% { transform: scale(1) rotate(0); filter: none; } 50% { transform: scale(1.18) rotate(-8deg); filter: drop-shadow(0 0 6px rgba(230,197,108,.9)); } }
 @keyframes ring { 0% { box-shadow: 0 0 0 0 rgba(0,0,0,.35); } 100% { box-shadow: 0 0 0 14px rgba(0,0,0,0); } }
 @keyframes drop { 0%, 100% { transform: translateY(0); } 50% { transform: translateY(2px); } }

 /* ---------- Marquee: two rows that run opposite ways, pushed a little further by the scroll. ---------- */
 .marquee { --p: 0; }
 .track { animation: run 46s linear infinite; translate: calc(var(--p) * -120px) 0; }
 .track.reverse { animation-direction: reverse; translate: calc(var(--p) * 120px) 0; }
 .marquee:hover .track { animation-play-state: paused; }
 @keyframes run { to { transform: translateX(-50%); } }

 /* ---------- Film: scenes cross over, the old one sinking back, the new one coming forward. ---------- */
 .frame { opacity: 0; transition: opacity .7s ease; }
 .frame.on { opacity: 1; }
 /* Each frame zooms slowly toward its focus while it shows; the PDF's page slides up instead. */
 .kb { transform-origin: calc(var(--fx) * 100%) calc(var(--fy) * 100%); transform: scale(calc(1 + var(--k) * .12)); }
 .paper { transform: translateY(calc(var(--k) * -22%)); }
 .note { animation: enter .5s cubic-bezier(.2,.8,.2,1) both; }

 /* ---------- Story: three screens in a deck; --d is how far each is from the one shown (-1 next, 1 gone by). ---------- */
 .story { height: calc(var(--n) * 100svh + 20svh); }
 .card { --a: max(var(--d), calc(var(--d) * -1)); transform: translateY(calc(var(--d) * -16%)) scale(calc(1 - var(--a) * .14)) rotate(calc(var(--d) * -2.5deg)); opacity: calc(1 - var(--a) * 1.9); will-change: transform, opacity; }

 /* ---------- Trades: the metals turn as the section comes into view. ---------- */
 .metal.general { background: #f4f4f5; }
 .metal.gold { background: radial-gradient(circle at 35% 30%, #fff3c4, #e6c56c 45%, #9c7621); color: #4a3608; box-shadow: inset 0 -3px 6px rgba(0,0,0,.2); }
 .metal.silver { background: radial-gradient(circle at 35% 30%, #fff, #c7cbd1 50%, #7d838c); color: #2b2f35; box-shadow: inset 0 -3px 6px rgba(0,0,0,.2); }
 :global([data-seen]) .metal { animation: coin 1.4s cubic-bezier(.2,.8,.2,1) calc(var(--i) * .15s) both; }
 .trade { transition: transform .4s cubic-bezier(.2,.8,.2,1), box-shadow .4s; }
 .trade:hover { transform: translateY(-4px); box-shadow: 0 24px 40px -28px rgba(0,0,0,.4); }
 .trade:hover .metal { animation: coin 1s cubic-bezier(.2,.8,.2,1) both; }
 @keyframes coin { from { transform: rotateY(-540deg) scale(.6); opacity: 0; } }

 /* ---------- Devices: the PC, the Desktop window and the phone at three depths. ---------- */
 .devices { --p: .5; }
 .collage { perspective: 1600px; }
 .layer.pc { transform: translateY(calc((.5 - var(--p)) * 60px)) rotateY(calc((.5 - var(--p)) * 10deg)); }
 .layer.win { transform: translateY(calc((.5 - var(--p)) * 200px)) scale(calc(.94 + var(--p) * .1)); }
 .layer.ph { transform: translateY(calc((.5 - var(--p)) * 340px)) rotate(calc((.5 - var(--p)) * -16deg)); }

 /* ---------- The rest, and safety: icons draw themselves once in view. ---------- */
 .safety :global(.draw svg *) { stroke-dasharray: 80; stroke-dashoffset: 80; }
 .safety:global([data-seen]) :global(.draw svg *) { animation: draw 1.4s cubic-bezier(.3,.7,.2,1) forwards; }
 .safety :global(li:nth-child(2) .draw svg *) { animation-delay: .15s; } .safety :global(li:nth-child(3) .draw svg *) { animation-delay: .3s; } .safety :global(li:nth-child(4) .draw svg *) { animation-delay: .45s; }
 .rest:global([data-seen]) .more { animation: enter .7s cubic-bezier(.2,.8,.2,1) calc(var(--i) * 70ms) both; }
 @keyframes draw { to { stroke-dashoffset: 0; } }

 .calc { height: 3rem; width: 100%; border-radius: 0.5rem; border: 1px solid var(--input); background: #fff; padding: 0 0.85rem; font-size: 1.125rem; font-variant-numeric: tabular-nums; }
 .calc:focus-visible { outline: 2px solid #000; outline-offset: 2px; }

 @media (prefers-reduced-motion: reduce) {
  .orb, .streak, .floater .bob, .fx :global(svg), .fx, .fx::after, .dl, .intro > :global(*), .screen, .phone, .slip, .track, :global([data-seen]) .metal, .trade:hover .metal, .rest:global([data-seen]) .more { animation: none !important; }
  .streak { stroke-dashoffset: 0; }
  .safety :global(.draw svg *) { stroke-dashoffset: 0; animation: none !important; }
  .frame, .trade { transition: none; }
  .kb, .paper { transform: none; }
 }
</style>
