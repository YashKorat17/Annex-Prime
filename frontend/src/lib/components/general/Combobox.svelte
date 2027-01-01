<script lang="ts">
 import { untrack } from 'svelte';
 import { Combobox } from 'bits-ui';
 import { BadgeCheck, Check, ChevronsUpDown } from '@lucide/svelte';
 // Searchable picker. `text` is what each option is searched by (name, phone, code, QR…);
 // an exact QR or code typed by a barcode scanner is listed first, so Enter picks it.
 // `search` (the API's vector search, spelling-tolerant) returns option values best first; they follow the
 // exact matches, then options holding every typed word that it did not find.
 // `free`: what is typed may be kept as it is (a work's product that is not in products): the list begins with "Use …", which hands the text
 // to free; `typed` is that text, shown in the box while no option is picked. Enter on text that is an option's code takes that option all
 // the same; Shift+Enter, or "Use …", keeps it as text.
 // `code`: Enter on text that is a product's label code (a barcode scanner types it) hands it over before it is kept as text; true: it was
 // one, and the box says what is picked then.
 // db: the option is a product saved in the company's products. A picker that also takes typed names (bills and works) marks these with
 // an icon, in the list and in the box once picked, so a name that is only typed is told apart: it has none.
 // group: the heading an option stands under (a product's category). The options come sorted by it; in a search the group of the closest
 // match goes first. A grouped list shows more at once, as it is read by its headings.
 type Option = { value: string; label: string; hint?: string; text: string; exact?: string[]; searchOnly?: boolean; db?: boolean; group?: string };
 // `shape`: how a free text is kept (a product typed on a bill: each word's first letter capital), so "Use …" shows it as it is saved.
 // `rank`: how much an option is wanted (a product: how often it was searched for and picked, then how often billed);
 // among equally close matches, and in the list before anything is typed, the most wanted go first.
 // `loading`: the options are still on their way, so an empty list says so and not that there are none.
 // `partial`: the options are only some of a long list, and search brings the others that match. Enter then waits for its answer, so it
 // picks what it would from the whole list, and not the closest of the few that are here.
 let {options, value=$bindable(''), placeholder='Search…', label, onchange, search, free, typed, code, shape, rank, loading=false, partial=false}: {options:Option[];value?:string;placeholder?:string;label:string;onchange?:(value:string)=>void;search?:(q:string)=>Promise<string[]>;free?:(text:string,fromBlur?:boolean)=>void;typed?:string;code?:(text:string)=>boolean;shape?:(text:string)=>string;rank?:(value:string)=>number;loading?:boolean;partial?:boolean}=$props();
 const freeValue='free';
 let query=$state('');let open=$state(false);let ranked=$state<string[]>([]);let pending=$state(false);let pendingFree=$state('');let dirty=$state(false);
 // Only the newest search's answer counts; an older, slower one is ignored. It is asked for once the typing pauses, or at once when
 // Enter waits for it (hurry).
 let asked=0,hurry:(()=>void)|undefined;
 $effect(()=>{const q=query.trim(),ask=!!q&&!!search;ranked=[];pending=ask;hurry=undefined;if(!ask)return;const n=++asked;
  const run=()=>{clearTimeout(t);hurry=undefined;search!(q).then(ids=>{if(n===asked)ranked=ids}).catch(()=>{if(n===asked)entered=''}).finally(()=>{if(n===asked)pending=false})};
  const t=setTimeout(run,150);hurry=run;return()=>clearTimeout(t)});
 // entered: the text Enter was pressed on while its answer was still on its way (partial); ahead: what was typed on meanwhile, which goes
 // where the pick puts the cursor (a line's weight); moved: another option was chosen with the arrows, which Enter takes at once.
 let entered='',ahead='',moved=false;
 // The answer is here: Enter takes what stands first in the list now, as the library would. Without an answer nothing is picked.
 $effect(()=>{if(pending)return;const text=entered,keys=ahead;entered='';ahead='';untrack(()=>{
  if(text&&text===query.trim()){const first=shown[0];
   // The answer may have brought the product whose code, or whose label, this is.
   if(coded)take(coded);else if(code?.(text))handed();else if(freeText)applyFree();else if(first)take(first)}
  if(keys)setTimeout(()=>document.execCommand('insertText',false,keys))})});
 let grouped=$derived(options.some(o=>o.group));let most=$derived(grouped?200:50);
 // The closest match goes first: an exact code or QR, then the name itself, names that start with the text, names with
 // a word starting with each typed word, then any holding every typed word; the API's spelling-tolerant finds follow,
 // best first. Within each step the most wanted come first (rank), then the shorter name, which is the closer one.
 let nearest=$derived.by(()=>{const q=query.trim().toLowerCase();const want=(o:Option)=>rank?.(o.value)??0;
  if(!q){const base=options.filter(o=>!o.searchOnly);return rank?base.toSorted((a,b)=>want(b)-want(a)).slice(0,most):base.slice(0,most)}
  const words=q.split(/\s+/),found=new Map(ranked.map((id,i)=>[id,i]));
  const step=(o:Option)=>{if(o.exact?.some(x=>x.toLowerCase()===q))return 0;const name=o.label.toLowerCase();if(name===q)return 1;if(name.startsWith(q))return 2;
   const parts=name.split(/[\s·,/-]+/);if(words.every(w=>parts.some(p=>p.startsWith(w))))return 3;if(words.every(w=>o.text.toLowerCase().includes(w)))return 4;return found.has(o.value)?5:-1};
  return options.map(o=>({o,s:step(o)})).filter(x=>x.s>=0).sort((a,b)=>a.s-b.s||(a.s===5?found.get(a.o.value)!-found.get(b.o.value)!:want(b.o)-want(a.o)||a.o.label.length-b.o.label.length)).slice(0,most).map(x=>x.o)});
 let shown=$derived.by(()=>{if(!grouped)return nearest;const by=new Map<string,Option[]>();for(const o of nearest){const g=by.get(o.group??'');if(g)g.push(o);else by.set(o.group??'',[o])}return [...by.values()].flat()});
 let selected=$derived(options.find(o=>o.value===value));
 // The option whose code or QR code is typed, where typed text may also be kept. "Use …" stands above it, but Enter takes the option: a
 // scanner presses Enter right behind the code, and a code is no product's name.
 let coded=$derived(free&&query.trim()&&shown[0]?.exact?.some(x=>x.toLowerCase()===query.trim().toLowerCase())?shown[0]:undefined);
 // A form opens before its lists, so what was picked may get its name only now. When somebody already types over it, the box keeps what it
 // said before (held) until the list closes, or the name would take the place of what they are typing.
 let held=$state<string>();$effect(()=>{if(!open)held=undefined});
 // The icon in the box goes while another name is being typed over the picked product.
 let inDb=$derived(!!selected?.db&&!query);
 // Offered while the text is not exactly an option's name.
 let freeText=$derived(free&&query.trim()&&!options.some(o=>o.label.toLowerCase()===query.trim().toLowerCase())?(shape?.(query.trim())??query.trim()):'');
 // A value cleared from outside (a line just added) empties the box too; the library keeps the last text.
 let box=$state<HTMLInputElement|null>(null);
 $effect(()=>{if(!value&&box)box.value=typed??''});
 // The library makes the first option active only as the text changes, but the list can change after that (the API's
 // answer, or a selected option taking the highlight as it opens), so its input handler is run again and Enter picks the first.
 let top=$derived(shown[0]?.value??(freeText?freeValue:undefined));
 $effect(()=>{if(!top||!query.trim()||!open)return;const t=setTimeout(()=>box?.dispatchEvent(new Event('input',{bubbles:true})));return()=>clearTimeout(t)});

 // A shortcut (a key with Alt, Ctrl or ⌘: Alt+2 adds a payment row, Alt+S saves) belongs to the page, not to the list. The
 // library opens a closed list on any key, so it is kept shut for these; typing or pasting still opens it, through oninput.
 // Alt+↓ and Alt+↑ are the list's own.
 let shortcut=false;
 function setOpen(v:boolean){if(v&&shortcut)return;open=v}
 // The list also closes when focus moves on to another field (a shortcut can move it there), not only on a click outside.
 let wrap=$state<HTMLDivElement|null>(null);let list=$state<HTMLElement|null>(null);
 function commitPending(){if(!dirty||!free)return;const q=pendingFree.trim();dirty=false;pendingFree='';query='';if(q!==(selected?.label??'')){value='';free(q,true)}}
 function left(e:FocusEvent){const to=e.relatedTarget as Node|null;if(to&&!wrap?.contains(to)&&!list?.contains(to)){if(!entered)commitPending();if(open)open=false}}

 // What was typed is an option now, or was handed over: the box says what is picked.
 function handed(){open=false;query='';pendingFree='';dirty=false;if(box)box.value=selected?.label??typed??''}
 function take(o:Option){value=o.value;onchange?.(o.value);handed()}
 function onInputKeyDown(e: KeyboardEvent) {
  if ((e.altKey || e.ctrlKey || e.metaKey) && e.key !== 'ArrowDown' && e.key !== 'ArrowUp') { shortcut = true; queueMicrotask(() => { shortcut = false; }); }
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') moved = true;
  const plain = !e.altKey && !e.ctrlKey && !e.metaKey;
  if (entered && plain && (e.key.length === 1 || e.key === 'Enter')) { e.preventDefault(); e.stopPropagation(); if (e.key.length === 1) ahead += e.key; return; }
  const chosen = moved && open;
  if (e.key === 'Enter' && plain && !e.shiftKey && !e.isComposing && coded && !chosen) { e.preventDefault(); e.stopPropagation(); take(coded); return; }
  if (e.key === 'Enter' && !e.shiftKey && !e.altKey && code && !chosen) {
   const text = query.trim() || box?.value?.trim() || '';
   if (text && code(text)) { e.preventDefault(); e.stopPropagation(); handed(); return; }
  }
  if (e.key === 'Enter' && plain && !e.shiftKey && !e.isComposing && partial && pending && !moved) { e.preventDefault(); e.stopPropagation(); entered = query.trim(); hurry?.(); return; }
  if ((e.key === 'Enter' && (e.shiftKey || e.altKey)) || ((e.code === 'KeyU' || e.key === 'u' || e.key === 'U') && e.altKey && !e.ctrlKey)) {
   const text = query.trim() || box?.value?.trim() || typed || '';
   if (free && text) {
    e.preventDefault();
    e.stopPropagation();
    value = '';
    dirty = false;
    pendingFree = '';
    free(text);
    open = false;
    query = '';
   }
  }
 }
 function applyFree() {
  const text = query.trim() || box?.value?.trim() || typed || '';
  if (free && text) {
   value = '';
   dirty = false;
   pendingFree = '';
   free(text);
   open = false;
   query = '';
  }
 }
</script>
{#snippet dbIcon(cls: string)}<span class={cls} role="img" aria-label="Saved in your products" title="Saved in your products"><BadgeCheck class="size-4 fill-emerald-600 stroke-white"/></span>{/snippet}
<Combobox.Root type="single" bind:value bind:open={() => open, setOpen} items={options} inputValue={held??selected?.label??typed??''} onValueChange={v=>{const q=query.trim()||pendingFree.trim();query='';pendingFree='';dirty=false;if(v===freeValue){value='';free?.(q);return}onchange?.(v)}} onOpenChangeComplete={o=>{if(!o&&!entered){commitPending();query=''}}}>
 <div class="relative" bind:this={wrap}>
  <Combobox.Input bind:ref={box} aria-label={label} {placeholder} class={['border-input h-9 w-full rounded-md border bg-white pr-8 text-sm shadow-xs outline-none focus-visible:ring-3 focus-visible:ring-ring/30', inDb ? 'pl-8' : 'pl-2.5', freeText && 'pr-28']} oninput={e=>{if(value&&!selected)held??=typed??'';if(e.currentTarget.value!==query){entered='';ahead='';moved=false}query=e.currentTarget.value;pendingFree=query;dirty=true;open=true}} onkeydown={onInputKeyDown} onblur={left}/>
  {#if inDb}{@render dbIcon('absolute top-0 left-2.5 grid h-9 place-items-center')}{/if}
  {#if freeText}
   <button type="button" class="absolute top-1.5 right-8 flex h-6 items-center gap-1 rounded bg-muted px-1.5 text-xs font-medium text-foreground hover:bg-muted/80" title="Use typed custom name (Shift+Enter or Alt+U)" onclick={e=>{e.preventDefault();e.stopPropagation();applyFree()}}>
    <span class="max-w-20 truncate">Use “{freeText}”</span>
    <kbd class="rounded border bg-white px-1 text-[10px] font-mono shadow-2xs">⇧↵</kbd>
   </button>
  {/if}
  <Combobox.Trigger class="text-muted-foreground absolute top-0 right-0 grid h-9 w-8 place-items-center" aria-label={`Show ${label} options`}><ChevronsUpDown class="size-4"/></Combobox.Trigger>
 </div>
 <Combobox.Portal>
  <Combobox.Content bind:ref={list} sideOffset={4} class="z-50 max-h-72 w-(--bits-combobox-anchor-width) min-w-56 overflow-y-auto rounded-md border bg-white p-1 shadow-md">
   {#if freeText}
    <Combobox.Item value={freeValue} label={freeText} class="flex cursor-pointer items-center justify-between gap-2 rounded border-b bg-muted/40 px-2 py-1.5 data-highlighted:bg-muted">
     <span class="min-w-0">
      <span class="block truncate font-medium">Use “{freeText}” (Custom product)</span>
      <span class="label block truncate">Not in database: keep as typed without vector search</span>
     </span>
     <kbd class="rounded border bg-white px-1.5 py-0.5 text-[10px] font-mono shadow-2xs">Shift+↵</kbd>
    </Combobox.Item>
   {/if}
   {#each shown as o,i (o.value)}
    {#if grouped&&o.group!==shown[i-1]?.group}<p class="text-muted-foreground px-2 pt-2 pb-1 text-xs font-medium" translate="no">{o.group}</p>{/if}
    <Combobox.Item value={o.value} label={o.label} class="flex cursor-pointer items-center gap-2 rounded px-2 py-1.5 data-highlighted:bg-muted">
     {#snippet children({selected})}<Check class={['size-4 shrink-0',!selected&&'invisible']}/><span class="min-w-0 flex-1"><span class="block truncate">{o.label}</span>{#if o.hint}<span class="label block truncate">{o.hint}</span>{/if}</span>{#if o===coded}<kbd class="rounded border bg-white px-1.5 py-0.5 text-[10px] font-mono shadow-2xs">↵</kbd>{/if}{#if o.db}{@render dbIcon('shrink-0')}{/if}{/snippet}
    </Combobox.Item>
   {:else}{#if !freeText}<p class="label px-2 py-2">{pending?'Searching…':loading?'Loading…':partial&&!query.trim()?placeholder:'No matches.'}</p>{/if}{/each}
  </Combobox.Content>
 </Combobox.Portal>
</Combobox.Root>
