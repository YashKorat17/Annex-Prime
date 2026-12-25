<script lang="ts">
 import * as Table from '$lib/components/ui/table';
 import { onMount } from 'svelte';
 import { Check, Minus } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { everyPlan, planPrice, planTerm, sitePlans, type SitePlans } from '$lib/sitedata';
 import { accessLabel, type Access } from '$lib/types';
 // The plans root made in the root console and left on (GET /api/public/plans), cheapest first, and what each opens. Signed
 // out, each leads to registering; signed in (inside the workspace), the account's own plan is marked, and another is asked
 // for from Customer care: AnnexOne takes no payments online, so a plan is given to the account by AnnexOne.
 let { access = null, signedIn = false }: { access?: Access | null; signedIn?: boolean } = $props();
 let data = $state<SitePlans | null>(null);
 let error = $state('');
 function load() { error = ''; sitePlans().then(d => data = d).catch(e => error = (e as Error).message); }
 onMount(load);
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
   {#each plans as p (p.id)}{const mine = $derived(signedIn && access?.planId === p.id)}<section class={['grid content-start gap-5 border-r border-b p-6 sm:p-8', mine ? 'bg-[#fffbeb]' : 'bg-white']} aria-labelledby={`plan-${p.id}`}>
    <div class="grid gap-2">
     <div class="flex flex-wrap items-center gap-2"><h2 id={`plan-${p.id}`} class="text-xl font-semibold">{p.name}</h2>{#if mine}<span class="rounded-full bg-black px-2.5 py-0.5 text-xs font-medium text-white">Your plan</span>{:else if p.default}<span class="rounded-full border px-2.5 py-0.5 text-xs font-medium">New accounts start here</span>{/if}</div>
     {#if p.about}<p class="text-sm text-muted-foreground">{p.about}</p>{/if}
    </div>
    <p class="flex items-baseline gap-2"><span class="text-4xl font-semibold tracking-tight tabular-nums">{planPrice(p)}</span>{#if p.pricePaise > 0}<span class="text-sm text-muted-foreground">for {planTerm(p.days)}</span>{:else if p.days}<span class="text-sm text-muted-foreground">for {planTerm(p.days)}</span>{/if}</p>
    <ul class="grid gap-1.5 text-sm"><li>{people(p.maxUsers)}</li><li>{companies(p.maxCompanies)}</li><li>{p.features.length} of {data.features.length} parts opened</li></ul>
    {#if !signedIn}<Button href="/register" variant={p.default ? 'default' : 'outline'}>Create account</Button>
    {:else if mine}<Button variant="outline" disabled>Your plan</Button>
    {:else}<Button href="/care?tab=problems" variant="outline" title="Send AnnexOne a problem report with the topic Plan">Ask for {p.name}</Button>{/if}
   </section>{/each}
  </div>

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
   <p class="text-sm text-muted-foreground">Prices are in Indian rupees. A plan is given to your account by AnnexOne; {signedIn ? 'ask for one, or a change, from Customer care → Problems.' : 'after you register, ask for one inside AnnexOne.'}</p>
  </section>
 {/if}
</div>
