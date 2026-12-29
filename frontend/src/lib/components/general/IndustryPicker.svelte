<script lang="ts">
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { industries, industryByKey, industryIcons, type IndustryKey } from '$lib/industry';
 // What kind of business it is (industry.ts), on registering and on a new company: jewellery then works in gold or silver; any other
 // works in General (no touch or fine), counted by weight or pieces as the industry usually counts, which the owner may change.
 let {industry=$bindable(),worksIn=$bindable(),countBy=$bindable(),label='Your business'}:{industry:IndustryKey|'';worksIn:string;countBy:string;label?:string}=$props();
 let chosen=$derived(industryByKey(industry));
 function pick(key:IndustryKey){const ind=industryByKey(key)!;industry=key;if(ind.gold){if(worksIn!=='gold'&&worksIn!=='silver')worksIn='gold'}else{worksIn='general';countBy=ind.count}}
</script>
<div class="grid gap-1.5" role="radiogroup" aria-label={label}>
 <span class="label">{label}</span>
 <div class="grid grid-cols-2 gap-1.5 sm:grid-cols-3">{#each industries as ind (ind.key)}{const Icon=$derived(industryIcons[ind.key])}
  <button type="button" role="radio" aria-checked={industry===ind.key} title={ind.hint} class={['flex items-center gap-2 rounded-2xl border px-2.5 py-2 text-left text-sm transition hover:bg-muted',industry===ind.key&&'border-black ring-1 ring-black']} onclick={()=>pick(ind.key)}><Icon class="size-4 shrink-0"/><span class="min-w-0 text-[13px] leading-tight font-medium break-words">{ind.name}</span></button>
 {/each}</div>
 {#if chosen}<span class="label text-xs">{chosen.hint}.</span>{/if}
</div>
{#if chosen?.gold}<div class="grid gap-1.5" role="radiogroup" aria-label="Works in">
 <span class="label">Works in</span>
 <div class="grid grid-cols-2 gap-2">{#each [['gold','Gold','Gold jewellery and bullion'],['silver','Silver','Silver ornaments and articles']] as [value,name,hint] (value)}<button type="button" role="radio" aria-checked={worksIn===value} class={['grid gap-0.5 rounded-2xl border p-2.5 text-left transition hover:bg-muted',worksIn===value&&'border-black ring-1 ring-black']} onclick={()=>worksIn=value}><span class="flex items-center gap-1.5 font-medium"><span class={['metal-dot',value]}></span>{name}</span><span class="label text-xs leading-tight">{hint}</span></button>{/each}</div>
 <span class="label text-xs">The other metal can be added later in Settings → Metal and weights.</span>
</div>
{:else if chosen}<label class="grid gap-1.5"><span class="label">Count your goods by</span><NativeSelect class="w-full" bind:value={countBy}><option value="g">Weight in grams (g)</option><option value="kg">Weight in kilograms (kg)</option><option value="pcs">{`Pieces: bills take ${chosen.piece} and a rate for each`}</option></NativeSelect><span class="label text-xs">No touch or fine: stock and bills go by weight or {chosen.piece}.</span></label>{/if}
