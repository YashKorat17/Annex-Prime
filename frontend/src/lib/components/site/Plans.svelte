<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { onMount } from 'svelte';
 import { Check, CircleCheck, CircleX, Clock, Minus, Wallet } from '@lucide/svelte';
 import { Spinner } from '$lib/components/ui/spinner';
 import { Button } from '$lib/components/ui/button';
 import * as Dialog from '$lib/components/ui/dialog';
 import PlanCheckout, { type PayInfo, type PlanOrder } from './PlanCheckout.svelte';
 import { api, type Reply } from '$lib/api';
 import { go, route } from '$lib/router.svelte';
 import { money } from '$lib/types';
 import { everyPlan, planPrice, planTerm, sitePlans, type SitePlan, type SitePlans } from '$lib/sitedata';
 import { accessLabel, type Access } from '$lib/types';
 // The plans root made in the root console and left on (GET /api/public/plans), cheapest first, and what each opens. Signed
 // out, each leads to registering; signed in (inside the workspace), the account's own plan is marked, and the owner buys or renews
 // one (PlanCheckout: PhonePe, or a bank transfer AnnexOne approves) while root takes payments; else it is asked for from Customer care.
 // Back from PhonePe, /plans?order=<id> asks how the payment went until it is paid or failed.
 let { access = null, signedIn = false }: { access?: Access | null; signedIn?: boolean } = $props();
 let data = $state<SitePlans | null>(null);
 let error = $state('');
 function load() { error = ''; sitePlans().then(d => data = d).catch(e => error = (e as Error).message); }
 onMount(load);
 let info = $state<PayInfo | null>(null);
 const loadInfo = () => api<Reply<PayInfo>>('/plans/pay').then(r => info = r.data).catch(() => info = null);
 onMount(() => { if (signedIn) void loadInfo(); });
 let payable = $derived(!!info && (info.phonepe || !!info.bank?.account || !!info.upi));
 let buying = $state<{ plan: SitePlan; renewing: boolean } | null>(null);
 // The order PhonePe came back with: asked every 3 seconds for two minutes while it is pending.
 let orderId = $derived(signedIn ? route.query.get('order') ?? '' : '');
 let order = $state<PlanOrder | null>(null); let orderError = $state('');
 $effect(() => {
  const id = orderId; order = null; orderError = ''; if (!id) return;
  let tries = 0, stop = false;
  const ask = async () => { try { order = (await api<Reply<PlanOrder>>(`/plans/orders/${encodeURIComponent(id)}`)).data; if (order.state === 'pending' && ++tries < 40 && !stop) setTimeout(ask, 3000); else void loadInfo(); } catch (e) { orderError = (e as Error).message; } };
  void ask(); return () => { stop = true; };
 });
 const day = (s: string) => new Intl.DateTimeFormat('en-IN', { day: 'numeric', month: 'short', year: 'numeric' }).format(new Date(s));
 const orderWords: Record<string, string> = { pending: 'Waiting for PhonePe', claimed: 'AnnexOne is checking the transfer', paid: 'Paid', failed: 'Not paid', rejected: 'Transfer not found' };
 let plans = $derived(data?.plans ?? []);
 // Features by their group, in the order the root console lists them.
 let groups = $derived.by(() => { const out: [string, NonNullable<SitePlans>['features']][] = []; for (const f of data?.features ?? []) { const g = out.find(x => x[0] === f.group); if (g) g[1].push(f); else out.push([f.group, [f]]); } return out; });
 const people = (n: number) => n ? `${n} team member${n === 1 ? '' : 's'} besides the owner` : 'Any number of team members';
 const companies = (n: number) => `${n || data?.maxCompanies || 5} compan${(n || data?.maxCompanies || 5) === 1 ? 'y' : 'ies'} on the account`;
 // Plans side by side like a table's cells: each draws its right and bottom rule, the grid its top and left.
 const columns = $derived(plans.length === 1 ? 'max-w-md' : plans.length === 2 || plans.length === 4 ? 'md:grid-cols-2' : plans.length === 3 ? 'md:grid-cols-3' : 'md:grid-cols-2 xl:grid-cols-3');
</script>

<div class="grid gap-12">
 <div class="grid max-w-2xl gap-3">
  <h1 class="text-3xl font-semibold tracking-tight sm:text-4xl">Plans</h1>
  <p class="text-muted-foreground">A plan decides which parts of AnnexOne an account opens and how many people and companies it holds. Every company on an account and its whole team share the owner’s plan.</p>
  {#if signedIn && access}<p class="text-sm">Your account is on <strong>{accessLabel(access)}</strong>.</p>{/if}
 </div>

 {#if error}<div class="grid justify-items-start gap-3 rounded-xl border p-6"><p class="font-medium">The plans could not be loaded</p><p class="text-sm text-muted-foreground">{error}</p><Button variant="outline" size="sm" onclick={load}>Try again</Button></div>
 {:else if !data}<div class="grid gap-4 md:grid-cols-3" aria-busy="true" aria-label="Loading plans">{#each [0, 1, 2] as i (i)}<div class="h-72 animate-pulse rounded-xl bg-muted"></div>{/each}</div>
 {:else if !plans.length}<div class="grid max-w-2xl gap-2 rounded-xl border p-6"><p class="font-medium">No plans are listed yet</p><p class="text-sm text-muted-foreground">{data.open ? 'Until they are, a new account opens every part of AnnexOne.' : 'Ask AnnexOne which plan suits your business.'}</p>{#if !signedIn}<div class="mt-2"><Button href="/register">Create account</Button></div>{/if}</div>
 {:else}
  <div class={['grid border-t border-l', columns]}>
   {#each plans as p (p.id)}{@const mine = signedIn && access?.planId === p.id}<section class={['grid content-start gap-5 border-r border-b p-6 sm:p-8', mine ? 'bg-[#fffbeb]' : 'bg-white']} aria-labelledby={`plan-${p.id}`}>
    <div class="grid gap-2">
     <div class="flex flex-wrap items-center gap-2"><h2 id={`plan-${p.id}`} class="text-xl font-semibold">{p.name}</h2>{#if mine}<span class="rounded-full bg-black px-2.5 py-0.5 text-xs font-medium text-white">Your plan</span>{:else if p.default}<span class="rounded-full border px-2.5 py-0.5 text-xs font-medium">New accounts start here</span>{/if}</div>
     {#if p.about}<p class="text-sm text-muted-foreground">{p.about}</p>{/if}
    </div>
    <p class="flex items-baseline gap-2"><span class="text-4xl font-semibold tracking-tight tabular-nums">{planPrice(p)}</span>{#if p.pricePaise > 0}<span class="text-sm text-muted-foreground">for {planTerm(p.days)}</span>{:else if p.days}<span class="text-sm text-muted-foreground">for {planTerm(p.days)}</span>{/if}</p>
    <ul class="grid gap-1.5 text-sm"><li>{people(p.maxUsers)}</li><li>{companies(p.maxCompanies)}</li><li>{p.features.length} of {data.features.length} parts opened</li></ul>
    {#if !signedIn}<Button href="/register" variant={p.default ? 'default' : 'outline'}>Create account</Button>
    {:else if mine && payable && p.pricePaise > 0 && p.days > 0}<Button variant="outline" onclick={() => buying = { plan: p, renewing: true }}><Wallet data-icon="inline-start"/>Renew {p.name}</Button>
    {:else if mine}<Button variant="outline" disabled>Your plan</Button>
    {:else if payable && p.pricePaise > 0}<Button class="bg-[#5f259f] hover:bg-[#4b1d7f]" onclick={() => buying = { plan: p, renewing: false }}><Wallet data-icon="inline-start"/>Buy {p.name}</Button>
    {:else}<Button href="/care?tab=problems" variant="outline" title="Send AnnexOne a problem report with the topic Plan">Ask for {p.name}</Button>{/if}
   </section>{/each}
  </div>

  {#if signedIn && info?.orders.length}<section class="grid gap-3" aria-labelledby="plan-payments"><h2 id="plan-payments" class="text-xl font-semibold">Your payments</h2>
   <div class="overflow-x-auto rounded-xl border"><Table.Root class="w-full min-w-[32rem] text-sm"><thead class="bg-muted text-left"><tr><th class="px-4 py-2.5 font-medium">Plan</th><th class="px-4 py-2.5 font-medium">Paid with</th><th class="px-4 py-2.5 text-right font-medium">Amount</th><th class="px-4 py-2.5 font-medium">Status</th><th class="px-4 py-2.5 font-medium">Date</th></tr></thead><tbody>
    {#each info.orders as o (o.id)}<tr class="border-t"><td class="px-4 py-2.5 font-medium">{o.planName}</td><td class="px-4 py-2.5">{o.method === 'phonepe' ? 'PhonePe' : `Bank transfer${o.ref ? ` · ${o.ref}` : ''}`}</td><td class="px-4 py-2.5 text-right tabular-nums">{money(o.amountPaise)}</td><td class="px-4 py-2.5"><span class={['rounded-full px-2 py-0.5 text-xs font-medium', o.state === 'paid' ? 'bg-emerald-100 text-emerald-800' : o.state === 'failed' || o.state === 'rejected' ? 'bg-red-100 text-red-800' : 'bg-amber-100 text-amber-900']}>{orderWords[o.state]}</span>{#if o.endsAt && o.state === 'paid'}<span class="label block text-xs">Until {day(o.endsAt)}</span>{/if}</td><td class="px-4 py-2.5 whitespace-nowrap">{day(o.createdAt)}</td></tr>{/each}
   </tbody></Table.Root></div></section>{/if}

  <section class="grid gap-4" aria-labelledby="every-plan">
   <h2 id="every-plan" class="text-xl font-semibold">In every plan</h2>
   <ul class="flex flex-wrap gap-2">{#each everyPlan as f (f)}<li class="rounded-full border px-3 py-1 text-sm">{f}</li>{/each}</ul>
  </section>

  <section class="grid gap-4" aria-labelledby="compare">
   <h2 id="compare" class="text-xl font-semibold">What each plan opens</h2>
   <div class="overflow-x-auto rounded-xl border">
    <Table.Root class="w-full min-w-[36rem] text-sm">
     <thead class="bg-muted text-left"><tr><th scope="col" class="px-4 py-3 font-medium">Part of AnnexOne</th>{#each plans as p (p.id)}<th scope="col" class="px-4 py-3 text-center font-medium">{p.name}</th>{/each}</tr></thead>
     {#each groups as [group, features] (group)}<tbody class="border-t">
      <tr><th scope="rowgroup" colspan={plans.length + 1} class="px-4 pt-4 pb-1 text-left font-semibold">{group}</th></tr>
      {#each features as f (f.key)}<tr class="border-t first:border-t-0"><th scope="row" class="px-4 py-2.5 text-left font-normal"><span class="block">{f.label}</span><span class="block text-xs text-muted-foreground">{f.about}</span></th>
       {#each plans as p (p.id)}<td class="px-4 py-2.5 text-center">{#if p.features.includes(f.key)}<Check class="mx-auto size-4" aria-label="Included"/>{:else}<Minus class="mx-auto size-4 text-muted-foreground/60" aria-label="Not included"/>{/if}</td>{/each}</tr>{/each}
     </tbody>{/each}
    </Table.Root>
   </div>
   <p class="text-sm text-muted-foreground">Prices are in Indian rupees. {payable ? `The account’s owner buys a plan here${info?.phonepe ? ' with PhonePe (UPI, cards, net banking)' : ''}${info?.bank?.account || info?.upi ? `${info?.phonepe ? ' or' : ''} by bank transfer` : ''}; it starts at once for every company on the account.` : `A plan is given to your account by AnnexOne; ${signedIn ? 'ask for a change from Customer care → Problems.' : 'after you register, buy or ask for one inside AnnexOne.'}`}</p>
  </section>
 {/if}
</div>

{#if buying && info}<PlanCheckout plan={buying.plan} {info} features={data?.features.length ?? 0} renewing={buying.renewing} endsAt={access?.endsAt} close={() => buying = null}/>{/if}

<Dialog.Root open={!!orderId} onOpenChange={o => { if (!o) go('/plans', true); }}>
 <Dialog.Content class="sm:max-w-sm">
  <div class="grid justify-items-center gap-3 py-2 text-center">
   {#if orderError}<CircleX class="size-12 text-red-600"/><Dialog.Title>{orderError}</Dialog.Title>
   {:else if !order || order.state === 'pending'}<Spinner class="size-12 text-[#5f259f]"/><Dialog.Title>Confirming your payment…</Dialog.Title><Dialog.Description>PhonePe is telling AnnexOne how it went. This takes a few seconds.</Dialog.Description>
   {:else if order.state === 'paid'}<span class="grid size-16 place-items-center rounded-full bg-emerald-600 text-white"><CircleCheck class="size-9"/></span><Dialog.Title class="text-xl">You’re on {order.planName}</Dialog.Title><Dialog.Description>Payment of {money(order.amountPaise)} received{order.endsAt ? `. Your plan runs until ${day(order.endsAt)}` : ''}. Every company on your account has it now.</Dialog.Description>
   {:else if order.state === 'claimed'}<Clock class="size-12 text-amber-600"/><Dialog.Title>AnnexOne is checking your transfer</Dialog.Title>
   {:else}<CircleX class="size-12 text-red-600"/><Dialog.Title>The payment did not go through</Dialog.Title><Dialog.Description>No money was taken for {order.planName}, or PhonePe gives it back. Try again, or choose another way to pay.</Dialog.Description>{/if}
   <Button class="mt-2 w-full" onclick={() => go('/plans', true)}>{order?.state === 'paid' ? 'Done' : 'Close'}</Button>
  </div>
 </Dialog.Content>
</Dialog.Root>
