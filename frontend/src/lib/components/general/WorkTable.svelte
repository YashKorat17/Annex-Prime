<script lang="ts">
 import { workShown } from '$lib/rateunit.svelte';
 import * as Table from '$lib/components/ui/table';
 import { dateLabel, grams, money, workCell, workGroups, type ERPRecord } from '$lib/types';
 // An employee's work under each work type, with that type's own columns; an affiliate partner's commissions are a group of their own.
 // Products are left out (a work can hold many, a line each); they show on the work's own page.
 let {rows}:{rows:ERPRecord[]}=$props();
 let groups=$derived(workGroups().map(([key,t])=>({key,...t,fields:t.fields.filter(f=>f.key!=='workItems'),rows:rows.filter(r=>r.type===key)})).filter(g=>g.rows.length));
 const show=workShown;
 const align=(type:string)=>type==='grams'||type==='rupees'?'num':type==='date'?'whitespace-nowrap':type==='comment'?'max-w-64 truncate':'';
</script>
<div class="grid gap-3">
 {#each groups as g (g.key)}<section class="grid gap-2">{#if groups.length>1}<h3 class="font-medium">{g.label}</h3>{/if}
  <div class="overflow-x-auto rounded-md border px-2"><Table.Root class="data-table w-full"><thead><tr><th>Reference</th>{#each g.fields as f (f.key)}<th class={align(f.type)}>{f.label}</th>{/each}</tr></thead><tbody>
   {#each g.rows as r (r.id)}<tr><td><a class="font-medium hover:underline" href={`/works/${r.id}`}>{r.code}</a></td>{#each g.fields as f (f.key)}<td class={align(f.type)}>{workCell(r,f,show)}</td>{/each}</tr>{/each}
  </tbody></Table.Root></div></section>
 {:else}<p class="label">No work since the last settlement.</p>{/each}
</div>
