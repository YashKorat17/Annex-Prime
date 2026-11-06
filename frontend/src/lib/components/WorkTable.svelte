<script lang="ts">
 import { dateLabel, grams, money, usedFields, workCell, workTypes, type ERPRecord } from '$lib/types';
 // An employee's work under each work type, with that type's own columns; an Annex Enterprise type leaves out columns none of its rows fill.
 let {rows}:{rows:ERPRecord[]}=$props();
 let groups=$derived(Object.entries(workTypes).map(([key,t])=>{const own=rows.filter(r=>r.type===key);return {key,label:t.label,fields:usedFields(t,own),rows:own}}).filter(g=>g.rows.length));
 const show={date:dateLabel,grams,rupees:money};
 const align=(type:string)=>['grams','rupees','count','qty','kg'].includes(type)?'num':type==='date'?'whitespace-nowrap':type==='comment'?'max-w-64 truncate':'';
</script>
<div class="grid gap-3">
 {#each groups as g (g.key)}<section class="grid gap-2">{#if groups.length>1}<h3 class="font-medium">{g.label}</h3>{/if}
  <div class="overflow-x-auto rounded-md border px-2"><table class="data-table w-full"><thead><tr><th>Reference</th>{#each g.fields as f (f.key)}<th class={align(f.type)}>{f.label}</th>{/each}</tr></thead><tbody>
   {#each g.rows as r (r.id)}<tr><td><a class="font-medium hover:underline" href={`/works/${r.id}`}>{r.code}</a></td>{#each g.fields as f (f.key)}<td class={align(f.type)}>{workCell(r,f,show)}</td>{/each}</tr>{/each}
  </tbody></table></div></section>
 {:else}<p class="label">No work since the last settlement.</p>{/each}
</div>
