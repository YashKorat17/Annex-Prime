<script lang="ts">
 import { Combobox } from 'bits-ui';
 import { Check, ChevronsUpDown } from '@lucide/svelte';
 // Searchable picker. `text` is what each option is searched by (name, phone, code, QR…);
 // an exact QR or code typed by a barcode scanner is listed first, so Enter picks it.
 // `search` (the API's vector search, spelling-tolerant) returns option values best first; they follow the
 // exact matches, then options holding every typed word that it did not find.
 type Option = { value: string; label: string; hint?: string; text: string; exact?: string[] };
 let {options, value=$bindable(''), placeholder='Search…', label, onchange, search}: {options:Option[];value?:string;placeholder?:string;label:string;onchange?:(value:string)=>void;search?:(q:string)=>Promise<string[]>}=$props();
 let query=$state('');let open=$state(false);let ranked=$state<string[]>([]);let pending=$state(false);
 // Only the newest search's answer counts; an older, slower one is ignored.
 let asked=0;
 $effect(()=>{const q=query.trim(),ask=!!q&&!!search;ranked=[];pending=ask;if(!ask)return;const n=++asked;const t=setTimeout(()=>search!(q).then(ids=>{if(n===asked)ranked=ids}).catch(()=>{}).finally(()=>{if(n===asked)pending=false}),150);return()=>clearTimeout(t)});
 let shown=$derived.by(()=>{const q=query.trim().toLowerCase();if(!q)return options.slice(0,50);const words=q.split(/\s+/);const exact=options.filter(o=>o.exact?.some(x=>x.toLowerCase()===q));
  const similar=ranked.map(id=>options.find(o=>o.value===id)).filter((o):o is Option=>!!o&&!exact.includes(o));
  return [...exact,...similar,...options.filter(o=>!exact.includes(o)&&!similar.includes(o)&&words.every(w=>o.text.toLowerCase().includes(w)))].slice(0,50)});
 let selected=$derived(options.find(o=>o.value===value));
 // A value cleared from outside (a line just added) empties the box too; the library keeps the last text.
 let box=$state<HTMLInputElement|null>(null);
 $effect(()=>{if(!value&&box)box.value=''});
 // The library makes the first option active only as the text changes, but the list can change after that (the API's
 // answer, or a selected option taking the highlight as it opens), so its input handler is run again and Enter picks the first.
 let top=$derived(shown[0]?.value);
 $effect(()=>{if(!top||!query.trim()||!open)return;const t=setTimeout(()=>box?.dispatchEvent(new Event('input',{bubbles:true})));return()=>clearTimeout(t)});
</script>
<Combobox.Root type="single" bind:value bind:open items={options} inputValue={selected?.label??''} onValueChange={v=>{query='';onchange?.(v)}} onOpenChangeComplete={o=>{if(!o)query=''}}>
 <div class="relative">
  <Combobox.Input bind:ref={box} aria-label={label} {placeholder} class="border-input h-9 w-full rounded-md border bg-white pr-8 pl-2.5 text-sm shadow-xs outline-none focus-visible:ring-3 focus-visible:ring-ring/30" oninput={e=>{query=e.currentTarget.value;open=true}}/>
  <Combobox.Trigger class="text-muted-foreground absolute top-0 right-0 grid h-9 w-8 place-items-center" aria-label={`Show ${label} options`}><ChevronsUpDown class="size-4"/></Combobox.Trigger>
 </div>
 <Combobox.Portal>
  <Combobox.Content sideOffset={4} class="z-50 max-h-72 w-(--bits-combobox-anchor-width) min-w-56 overflow-y-auto rounded-md border bg-white p-1 shadow-md">
   {#each shown as o (o.value)}
    <Combobox.Item value={o.value} label={o.label} class="flex cursor-pointer items-center gap-2 rounded px-2 py-1.5 data-highlighted:bg-muted">
     {#snippet children({selected})}<Check class={['size-4 shrink-0',!selected&&'invisible']}/><span class="min-w-0"><span class="block truncate">{o.label}</span>{#if o.hint}<span class="label block truncate">{o.hint}</span>{/if}</span>{/snippet}
    </Combobox.Item>
   {:else}<p class="label px-2 py-2">{pending?'Searching…':'No matches.'}</p>{/each}
  </Combobox.Content>
 </Combobox.Portal>
</Combobox.Root>
