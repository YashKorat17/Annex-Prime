<script lang="ts">
 import { onMount } from 'svelte';
 import { Button } from '$lib/components/ui/button';
 // The home page of the public site. Its one moment of motion is the touchstone at the top: gold is rubbed on a black stone
 // (the kasauti a jeweller tests touch on), the scale under it settles on the weight, and the fine is worked out from both.
 // Everything else stays still; the fine calculator below answers what is typed. With reduced motion it shows the end at once.

 // The worked example: 10.500 g at 91.60% touch with 0.40% wastage is 9.660 g of fine, as a bill line works it out
 // (types.ts priceLine: fine = net weight × (touch + wastage) ÷ 100).
 const sample = { weight: 10.5, touch: 91.6, wastage: 0.4 };
 const sampleFine = sample.weight * (sample.touch + sample.wastage) / 100;
 let shown = $state({ weight: 0, touch: 0, wastage: 0, fine: 0, stable: false, rubbed: false });
 let reduce = $state(false);

 onMount(() => {
  reduce = matchMedia('(prefers-reduced-motion: reduce)').matches;
  if (reduce) { shown = { ...sample, fine: sampleFine, stable: true, rubbed: true }; return; }
  // One clock for the whole moment (seconds): the streaks draw 0–1.3; the scale swings and settles 0.2–2.1; touch and
  // wastage read off at 2.1; the fine counts up 2.3–3.1.
  const start = performance.now();
  let frame = 0;
  const ease = (k: number) => 1 - Math.pow(1 - Math.min(1, Math.max(0, k)), 3);
  const tick = (now: number) => {
   const t = (now - start) / 1000;
   // A balance swings past the weight and settles on it: a damped wave, then still.
   const s = t - 0.2;
   const weight = s <= 0 ? 0 : s >= 1.9 ? sample.weight : sample.weight * ease(s / 0.35) + 0.034 * Math.exp(-s * 2.6) * Math.cos(s * 17);
   const read = t >= 2.1;
   shown = { weight: Math.max(0, weight), touch: read ? sample.touch : 0, wastage: read ? sample.wastage : 0, fine: sampleFine * ease((t - 2.3) / 0.8), stable: s >= 1.9, rubbed: t >= 1.3 };
   if (t < 3.2) frame = requestAnimationFrame(tick);
  };
  frame = requestAnimationFrame(tick);
  return () => cancelAnimationFrame(frame);
 });
 const g3 = (n: number) => n.toFixed(3);
 const p2 = (n: number) => n.toFixed(2);

 // The fine calculator: what a bill line does with the weight, touch and wastage, and the amount at a rate of fine.
 let weight = $state<number | null>(25);
 let touch = $state<number | null>(84);
 let wastage = $state<number | null>(2);
 let rate = $state<number | null>(null);
 const num = (n: number | null) => (n == null || Number.isNaN(Number(n)) ? 0 : Number(n));
 let fine = $derived(num(weight) * (num(touch) + num(wastage)) / 100);
 let amount = $derived(fine * num(rate));
 const inr = new Intl.NumberFormat('en-IN', { style: 'currency', currency: 'INR', maximumFractionDigits: 0 });

 // Who it is for: any trade on General, and gold and silver with everything a jeweller needs on top. Every line is in the app today.
 const trades: { key: string; title: string; lead: string; items: string[] }[] = [
  { key: 'general', title: 'General trade', lead: 'Any goods, sold by piece or by weight.', items: [
   'GST invoices, estimates, orders and payments',
   'Stock by product and rack, with low stock alerts',
   'Customer and vendor ledgers with statements',
  ] },
  { key: 'gold', title: 'Gold', lead: 'Jewellery and bullion, to the milligram.', items: [
   'Stock at every touch, and bills worked out in fine',
   'Payments in cash, fine gold or a fine cut at the day’s rate',
   'Karigar work by weight, pieces or difference',
  ] },
  { key: 'silver', title: 'Silver', lead: 'Ornaments and articles, by gram or by kilo.', items: [
   'Rates a kilo or a gram, as your trade quotes them',
   'Fine silver balances for every customer and vendor',
   'Metal stock book of fine silver in and out',
  ] },
 ];
 // What the workspace keeps, by the part of the business it serves. Every line here is something the app does today.
 const areas: { title: string; lead: string; items: string[] }[] = [
  { title: 'The counter', lead: 'Bills the way your customers settle them.', items: [
   'Wholesale invoices, retail invoices with the payment taken on the bill, estimates and orders',
   'Payments in cash, UPI or bank, and for gold and silver in fine metal or as a fine cut at the day’s rate',
   'GST worked out per line: CGST and SGST inside your state, IGST outside it',
   'Each customer’s and vendor’s ledger, in rupees and in fine metal, with a statement to print or share',
  ] },
  { title: 'The stock room', lead: 'Stock by product, rack and, for metal, by touch.', items: [
   'Products with their stock by weight or pieces, and racks that show what sits on each tray',
   'Range groups such as Chain 40–50%, nested inside each other, each with its own minimum',
   'A low stock list ranked by how soon each product runs out, and an order to your vendor from the same list',
   'A metal stock book for gold, silver and any other metal you add',
  ] },
  { title: 'The workshop', lead: 'Material given out, work brought back, and what each worker is owed.', items: [
   'Works paid by net weight, by pieces, by both, or by the difference given and returned, from your own templates',
   'Processes such as wax, casting and setting, run as jobs for your customers',
   'Return dates learnt from past work, with a notice when a job runs late',
   'Pay slips and statements for every employee, and settlements that close an account cleanly',
  ] },
 ];
 const more: [string, string][] = [
  ['Annex Ecosystem', 'Invoices travel between companies on AnnexOne by username or GSTIN, and land in the buyer’s books.'],
  ['Online links', 'A shopping link per customer or a whole shop on its own address, with live stock and web orders.'],
  ['Insights', 'Forecasts of what will sell, what to reorder and from whom, and how each customer pays.'],
  ['Companies', 'Up to five companies on one account, each with its own GSTIN and books, switched from the sidebar.'],
  ['Team', 'Roles for owners, admins, managers, accountants, staff and viewers, with every change in the activity log.'],
  ['Customer care', 'Your customers report problems from a link; you answer them in one place.'],
 ];
</script>

<!-- Hero: what the business is, and the touchstone. -->
<section class="mx-auto grid max-w-6xl items-center gap-12 px-4 pt-14 pb-20 sm:px-6 lg:grid-cols-[1.05fr_1fr] lg:pt-20 lg:pb-28">
 <div class="grid max-w-xl gap-6">
  <p class="text-sm font-medium tracking-wide text-muted-foreground uppercase">Billing, stock and accounts · made for gold and silver</p>
  <h1 class="text-[2.6rem] leading-[1.05] font-semibold tracking-[-0.035em] text-balance sm:text-6xl">Your business books, kept right to the last gram.</h1>
  <p class="max-w-[34rem] text-lg leading-relaxed text-pretty text-muted-foreground">AnnexOne runs any trade: GST invoices, stock, payments, ledgers and your team. Gold and silver businesses get everything a jeweller needs on top: stock by weight and touch, bills in fine, payments in cash or metal, and the workshop’s issue and return. On the counter PC, the owner’s phone and the printer at the back.</p>
  <div class="flex flex-wrap gap-3">
   <Button href="/register" size="lg" class="h-12 px-6 text-base">Create your company</Button>
   <Button href="/login" size="lg" variant="outline" class="h-12 px-6 text-base">Sign in</Button>
  </div>
  <p class="text-sm text-muted-foreground">Register with an email code. <a href="/plans" class="font-medium text-black underline underline-offset-4">See the plans</a></p>
 </div>

 <figure class="touchstone relative overflow-hidden rounded-2xl bg-black text-white shadow-[0_30px_60px_-30px_rgba(0,0,0,.55)]" class:still={reduce} aria-label={`A touchstone and scale: ${g3(sample.weight)} g at ${p2(sample.touch)}% touch with ${p2(sample.wastage)}% wastage is ${g3(sampleFine)} g of fine.`}>
  <svg viewBox="0 0 480 250" class="block w-full" aria-hidden="true">
   <defs>
    <clipPath id="stone-shape"><rect width="480" height="250"/></clipPath>
    <filter id="stone-grain" x="0" y="0" width="100%" height="100%"><feTurbulence type="fractalNoise" baseFrequency="1.1" numOctaves="2" seed="4" stitchTiles="stitch"/><feColorMatrix type="saturate" values="0"/></filter>
    <filter id="rubbed" x="-5%" y="-40%" width="110%" height="180%"><feTurbulence type="fractalNoise" baseFrequency="0.9 0.25" numOctaves="2" seed="11" result="t"/><feDisplacementMap in="SourceGraphic" in2="t" scale="7"/></filter>
    <linearGradient id="gold-streak" x1="0" x2="1"><stop offset="0" stop-color="#7d5f17" stop-opacity=".2"/><stop offset=".18" stop-color="#c99a2e"/><stop offset=".6" stop-color="#e6c56c"/><stop offset="1" stop-color="#c99a2e" stop-opacity=".5"/></linearGradient>
   </defs>
   <g clip-path="url(#stone-shape)">
    <rect width="480" height="250" fill="#000"/>
    <rect width="480" height="250" filter="url(#stone-grain)" opacity=".09"/>
    <g filter="url(#rubbed)" fill="none" stroke-linecap="round">
     <path class="streak" style="--d:0s" d="M64 78 C 150 70, 270 76, 418 66" stroke="url(#gold-streak)" stroke-width="13"/>
     <path class="streak" style="--d:.28s" d="M72 118 C 168 112, 280 117, 410 108" stroke="url(#gold-streak)" stroke-width="11" opacity=".85"/>
     <path class="streak" style="--d:.56s" d="M80 156 C 180 151, 286 155, 402 149" stroke="#a1a1aa" stroke-width="9" opacity=".55"/>
    </g>
   </g>
  </svg>
  <dl class="grid gap-2.5 border-t border-white/15 px-6 py-5 text-[15px] tabular-nums sm:px-7" aria-hidden="true">
   <div class="flex items-baseline justify-between gap-4"><dt class="text-white/60">Weight</dt><dd class="flex items-baseline gap-3"><span class={['flex items-center gap-1.5 text-xs transition-colors duration-500',shown.stable?'text-white/80':'text-white/25']}><span class={['size-1.5 rounded-full transition-colors duration-500',shown.stable?'bg-[#e6c56c]':'bg-white/25']}></span>Stable</span><span class="w-28 text-right text-lg font-medium">{g3(shown.weight)} g</span></dd></div>
   <div class="flex items-baseline justify-between gap-4"><dt class="text-white/60">Touch, from the stone</dt><dd class={['w-28 text-right transition-opacity duration-300',shown.touch?'opacity-100':'opacity-30']}>{p2(shown.touch)}%</dd></div>
   <div class="flex items-baseline justify-between gap-4"><dt class="text-white/60">Wastage</dt><dd class={['w-28 text-right transition-opacity duration-300',shown.touch?'opacity-100':'opacity-30']}>{p2(shown.wastage)}%</dd></div>
   <div class="mt-1 flex items-baseline justify-between gap-4 border-t border-white/15 pt-3"><dt class="font-medium">Fine</dt><dd class="w-32 text-right text-2xl font-semibold text-[#e6c56c]">{g3(shown.fine)} g</dd></div>
  </dl>
  <figcaption class="sr-only">Touchstone test and scale reading</figcaption>
 </figure>
</section>

<!-- Who it is for: any trade, and gold and silver first. -->
<section id="trades" class="scroll-mt-20 border-t">
 <div class="mx-auto max-w-6xl px-4 py-16 sm:px-6">
  <h2 class="max-w-2xl text-3xl font-semibold tracking-tight text-balance sm:text-4xl">Choose what you trade in. The books follow.</h2>
  <p class="mt-4 max-w-2xl text-muted-foreground">Pick General, Gold or Silver when you register. Gold and silver open with touch, fine and metal rates ready; add more metals later in Settings.</p>
  <div class="mt-10 grid gap-4 md:grid-cols-3">
   {#each trades as t (t.key)}<div class={['grid content-start gap-3 rounded-2xl border p-6',t.key!=='general'&&'bg-[#fafafa]']}>
    <h3 class="flex items-center gap-2 text-xl font-semibold"><span class={['metal-dot',t.key]}></span>{t.title}</h3>
    <p class="text-muted-foreground">{t.lead}</p>
    <ul class="grid gap-2 text-[15px] leading-relaxed">{#each t.items as i}<li class="grid grid-cols-[0.75rem_1fr] gap-3"><span class="mt-[0.6em] size-1.5 rounded-full bg-black"></span><span>{i}</span></li>{/each}</ul>
   </div>{/each}
  </div>
 </div>
</section>

<!-- What it keeps, by the part of the business. -->
<section id="features" class="scroll-mt-20 border-t bg-[#fafafa]">
 <div class="mx-auto max-w-6xl px-4 py-20 sm:px-6">
  <h2 class="max-w-2xl text-3xl font-semibold tracking-tight text-balance sm:text-4xl">One set of books for the counter, the stock room and the workshop.</h2>
  <p class="mt-4 max-w-2xl text-muted-foreground">General goods, gold, silver and any other metal you trade each keep their own customers’ balances, stock and work, and the header switches between them.</p>
  <div class="mt-14 grid gap-12 md:grid-cols-3 md:gap-0 md:divide-x">
   {#each areas as a (a.title)}<div class="grid content-start gap-4 md:px-8 md:first:pl-0 md:last:pr-0">
    <h3 class="text-xl font-semibold">{a.title}</h3>
    <p class="text-muted-foreground">{a.lead}</p>
    <ul class="grid gap-3 text-[15px] leading-relaxed">{#each a.items as i}<li class="grid grid-cols-[0.75rem_1fr] gap-3"><span class="mt-[0.6em] size-1.5 rounded-full bg-black"></span><span>{i}</span></li>{/each}</ul>
   </div>{/each}
  </div>
 </div>
</section>

<!-- The fine calculator: the sum every bill line does. -->
<section id="fine" class="scroll-mt-20">
 <div class="mx-auto grid max-w-6xl gap-10 px-4 py-20 sm:px-6 lg:grid-cols-[1fr_1.1fr] lg:items-center">
  <div class="grid max-w-md content-start gap-4">
   <p class="text-sm font-medium tracking-wide text-muted-foreground uppercase">For gold and silver</p>
   <h2 class="text-3xl font-semibold tracking-tight sm:text-4xl">Work out the fine.</h2>
   <p class="text-muted-foreground">Every gold and silver line of an invoice, estimate or order does this sum: the net weight times touch plus wastage. Change the numbers to see it.</p>
   <p class="text-sm text-muted-foreground">Rates and GST come on top in the app, as your company sets them.</p>
  </div>
  <form class="grid gap-6 rounded-2xl border p-6 sm:p-8" onsubmit={e=>e.preventDefault()} aria-label="Fine calculator">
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

<!-- The rest of the workspace. -->
<section class="border-t">
 <div class="mx-auto max-w-6xl px-4 py-20 sm:px-6">
  <h2 class="max-w-2xl text-3xl font-semibold tracking-tight sm:text-4xl">And the rest of the business around it.</h2>
  <dl class="mt-12 grid gap-x-12 gap-y-8 sm:grid-cols-2 lg:grid-cols-3">
   {#each more as [term, about] (term)}<div class="grid content-start gap-1.5 border-t pt-5"><dt class="font-semibold">{term}</dt><dd class="text-muted-foreground">{about}</dd></div>{/each}
  </dl>
 </div>
</section>

<!-- Where it runs. -->
<section class="bg-black text-white">
 <div class="mx-auto grid max-w-6xl gap-12 px-4 py-20 sm:px-6 lg:grid-cols-[1fr_1.2fr]">
  <div class="grid content-start gap-4">
   <h2 class="text-3xl font-semibold tracking-tight sm:text-4xl">From the counter to the printer at the back.</h2>
   <p class="text-white/70">The same books open in any browser. A phone becomes a scanner, and one Windows PC prints everything without a print dialog.</p>
  </div>
  <div class="grid gap-8 sm:grid-cols-3 sm:gap-6">
   <div class="grid content-start gap-2"><h3 class="font-semibold">Counter PC</h3><p class="text-sm text-white/70">Keyboard shortcuts for billing: F2 for a product, F4 for the customer, Alt+S to save.</p></div>
   <div class="grid content-start gap-2"><h3 class="font-semibold">Phone and tablet</h3><p class="text-sm text-white/70">Add it to the home screen, sign in with a 6-digit M-Pin, and scan rack and product QR codes with the camera.</p></div>
   <div class="grid content-start gap-2"><h3 class="font-semibold">AnnexOne Desktop</h3><p class="text-sm text-white/70">AnnexOne as a Windows app: it prints bills, statements and tags as they are sent, and reads a weighing scale on a COM port.</p><a href="/downloads" class="mt-1 text-sm font-medium text-[#e6c56c] underline underline-offset-4">Download for Windows</a></div>
  </div>
 </div>
</section>

<!-- Safety, said plainly. -->
<section>
 <div class="mx-auto grid max-w-6xl gap-10 px-4 py-20 sm:px-6 lg:grid-cols-[1fr_1.2fr]">
  <h2 class="max-w-md text-3xl font-semibold tracking-tight sm:text-4xl">Your books stay yours, on devices you allow.</h2>
  <ul class="grid gap-5 text-[15px] leading-relaxed">
   <li class="grid gap-1"><strong class="font-semibold">An M-Pin for each device</strong><span class="text-muted-foreground">Set in Settings → Devices and safety, tied to a key that never leaves that browser, so a copied M-Pin is no use elsewhere.</span></li>
   <li class="grid gap-1"><strong class="font-semibold">A main device, confirmed by email</strong><span class="text-muted-foreground">It can sign the account out of every other device, and sees each device that is signed in.</span></li>
   <li class="grid gap-1"><strong class="font-semibold">Sign-ins checked for risk</strong><span class="text-muted-foreground">Repeated wrong tries lock the client, and suspicious activity blocks the device until it is cleared.</span></li>
   <li class="grid gap-1"><strong class="font-semibold">Every change on record</strong><span class="text-muted-foreground">The activity log shows who changed what and when, and each company’s data is kept apart from every other.</span></li>
  </ul>
 </div>
</section>

<section class="border-t bg-[#fafafa]">
 <div class="mx-auto flex max-w-6xl flex-wrap items-center justify-between gap-6 px-4 py-14 sm:px-6">
  <div class="grid gap-2"><h2 class="text-2xl font-semibold tracking-tight">Register your company with an email code.</h2><p class="text-muted-foreground">Then add customers and products, and make your first bill.</p></div>
  <div class="flex flex-wrap gap-3"><Button href="/register" size="lg">Create your company</Button><Button href="/plans" size="lg" variant="outline">See the plans</Button></div>
 </div>
</section>

<style>
 /* The streaks are drawn as if rubbed on the stone, one after another. */
 .streak { stroke-dasharray: 420; stroke-dashoffset: 420; animation: rub 0.75s cubic-bezier(.3,.7,.2,1) var(--d) forwards; }
 @keyframes rub { to { stroke-dashoffset: 0; } }
 .still .streak { animation: none; stroke-dashoffset: 0; }
 @media (prefers-reduced-motion: reduce) { .streak { animation: none; stroke-dashoffset: 0; } }
 .calc { height: 3rem; width: 100%; border-radius: 0.5rem; border: 1px solid var(--input); background: #fff; padding: 0 0.85rem; font-size: 1.125rem; font-variant-numeric: tabular-nums; }
 .calc:focus-visible { outline: 2px solid #000; outline-offset: 2px; }
</style>
