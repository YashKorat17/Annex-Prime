<script lang="ts">
 import { untrack } from 'svelte';
 import { Zap } from '@lucide/svelte';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { cn } from '$lib/utils';
 import { pageSizes, textSizes, type PrintOptions } from '$lib/types';
 import { answerPrintOptions, printAsk, savedPrintOptions } from '$lib/printoptions.svelte';
 // The Instant Print window of a statement (printoptions.svelte.ts): page size, orientation, margins, copies on one page and number
 // of copies. It opens on the statements' sheet from Settings with Print focused, so Enter prints at once; Enter in a field prints too. Two copies
 // side by side always lie landscape; back to one a page turns the sheet portrait again, the way a statement is made.
 let o = $state<PrintOptions>({ pageSize: 'A4', orientation: '', margin: '', perPage: 1, textSize: 'normal', copies: 1 });
 let printButton = $state<HTMLButtonElement | null>(null);
 // Each time it opens, it starts from what printed last.
 $effect.pre(() => { const a = printAsk.current; if (a) untrack(() => { o = savedPrintOptions(a.company); }); });
 const sizes: Record<string, string> = { A4: '210 × 297 mm', A5: '148 × 210 mm', Letter: '8.5 × 11 in', Legal: '8.5 × 14 in' };
 function submit(e: SubmitEvent) { e.preventDefault(); answerPrintOptions($state.snapshot(o)); }
</script>

<Dialog.Root bind:open={() => !!printAsk.current, v => { if (!v) answerPrintOptions(null); }}>
 <Dialog.Content class="sm:max-w-lg" onOpenAutoFocus={e => { e.preventDefault(); printButton?.focus(); }}>
  <Dialog.Header><Dialog.Title>Instant Print{printAsk.current ? ` · ${printAsk.current.title}` : ''}</Dialog.Title><Dialog.Description>AnnexOne Desktop prints it at once. It opens on the statements' page and text size from Settings → Printing → Statements; a change here is for this print only. Enter prints.</Dialog.Description></Dialog.Header>
  <form class="grid gap-4" onsubmit={submit}>
   <div class="grid gap-4 sm:grid-cols-2">
    <label class="grid gap-1.5"><span class="label">Page size</span><NativeSelect class="w-full" bind:value={o.pageSize}>{#each pageSizes as s (s)}<option value={s}>{s} ({sizes[s]})</option>{/each}{#if o.pageSize === 'Custom'}<option value="Custom">Custom, as Settings → Printing says</option>{/if}</NativeSelect></label>
    <label class="grid gap-1.5"><span class="label">Number of copies</span><Input type="number" min="1" max="99" step="1" inputmode="numeric" required bind:value={o.copies}/></label>
    <div class="grid gap-1.5"><span class="label">Orientation</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={o.orientation ?? ''} onValueChange={v => { if (v !== undefined) o.orientation = v as '' | 'landscape'; }} aria-label="Orientation">{#each [['', 'Portrait'], ['landscape', 'Landscape']] as [value, label] (value)}<ToggleGroup.Item {value} class="px-3" disabled={o.perPage === 2 && value === ''} title={o.perPage === 2 && value === '' ? 'Two copies on one page always print landscape' : undefined}>{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root></div>
    <div class="grid gap-1.5"><span class="label">Page margins</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={o.margin ?? ''} onValueChange={v => { if (v !== undefined) o.margin = v as '' | 'narrow' | 'wide'; }} aria-label="Page margins">{#each [['narrow', 'Narrow'], ['', 'Normal'], ['wide', 'Wide']] as [value, label] (value)}<ToggleGroup.Item {value} class="px-3">{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root></div>
    <div class="grid gap-1.5 sm:col-span-2"><span class="label">Text size</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={o.textSize || 'normal'} onValueChange={v => { if (v) o.textSize = v as PrintOptions['textSize']; }} aria-label="Text size">{#each textSizes as [value, label] (value)}<ToggleGroup.Item value={value || 'normal'} class="px-3">{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root></div>
    <div class="grid gap-1.5 sm:col-span-2"><span class="label">Copies on one page</span><ToggleGroup.Root type="single" variant="outline" size="sm" value={String(o.perPage)} onValueChange={v => { if (v) { const n = Number(v) as 1 | 2; o.perPage = n; o.orientation = n === 2 ? 'landscape' : ''; } }} aria-label="Copies on one page">{#each [[1, 'One a page'], [2, 'Two side by side (landscape)']] as const as [n, label] (n)}<ToggleGroup.Item value={String(n)} class="px-3">{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root></div>
   </div>
   {#if o.orientation === 'landscape' && o.perPage === 1}<p class="label text-amber-700">A statement is made for portrait; landscape stretches its columns across the sheet.</p>{/if}
   <Dialog.Footer><Button variant="ghost" onclick={() => answerPrintOptions(null)}>Cancel</Button><Button type="submit" bind:ref={printButton}><Zap data-icon="inline-start"/>{o.copies > 1 ? `Print ${o.copies} copies` : 'Print'}</Button></Dialog.Footer>
  </form>
 </Dialog.Content>
</Dialog.Root>
