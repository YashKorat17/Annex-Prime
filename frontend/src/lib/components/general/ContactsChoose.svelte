<script lang="ts">
 import { untrack } from 'svelte';
 import { Search } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import CadCategoryPicker from './CadCategoryPicker.svelte';
 // A list of people to tick, for a .vcf file going out or coming in (ContactsPage.svelte). kind and tags narrow what is listed; who is
 // ticked stays ticked while the list is narrowed, so people of several kinds or tags can be chosen one search after another.
 type Person = { key: string; name: string; about: string; phone: string; kind?: string; tags?: string[] };
 let { people, value = $bindable() }: { people: Person[]; value: Set<string> } = $props();
 let q = $state(''); let kind = $state(''); let tag = $state(''); let limit = $state(100);
 const counted = (of: (p: Person) => string[]) => { const n = new Map<string, number>(); for (const p of people) for (const w of of(p)) n.set(w, (n.get(w) ?? 0) + 1); return [...n].map(([name, count]) => ({ name, count })); };
 let kinds = $derived(counted(p => p.kind ? [p.kind] : []));
 let tags = $derived(counted(p => p.tags ?? []).sort((a, b) => a.name.localeCompare(b.name, 'en', { sensitivity: 'base' })));
 // Words match anywhere; a number typed with spaces or +91 finds the phone however it was written.
 let shown = $derived.by(() => {
  const typed = q.trim().toLowerCase(), words = typed.split(/\s+/).filter(Boolean), number = /^[\d\s()+-]+$/.test(typed) ? typed.replace(/\D/g, '').slice(-10) : '';
  return people.filter(p => (!kind || p.kind === kind) && (!tag || p.tags?.includes(tag))
   && (!words.length || (number.length >= 3 && p.phone.replace(/\D/g, '').includes(number)) || (t => words.every(w => t.includes(w)))(`${p.name} ${p.about} ${p.phone} ${(p.tags ?? []).join(' ')}`.toLowerCase())));
 });
 $effect(() => { void q; void kind; void tag; untrack(() => { limit = 100; }); });
 let on = $derived(shown.filter(p => value.has(p.key)).length);
 function put(keys: string[], tick: boolean) { const next = new Set(value); for (const k of keys) { if (tick) next.add(k); else next.delete(k); } value = next; }
</script>

<div class="grid min-w-0 gap-2">
 <div class="relative"><Search class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="pl-8" type="search" aria-label="Search contacts" placeholder="Search a name, number or city" bind:value={q}/></div>
 {#if kinds.length > 1 || tags.length}<div class="flex flex-wrap items-center gap-1.5">
  {#if kinds.length > 1}<Button type="button" size="sm" variant={kind ? 'outline' : 'default'} aria-pressed={!kind} onclick={() => kind = ''}>All</Button>{#each kinds as k (k.name)}<Button type="button" size="sm" variant={kind === k.name ? 'default' : 'outline'} aria-pressed={kind === k.name} onclick={() => kind = kind === k.name ? '' : k.name}>{k.name}</Button>{/each}{/if}
  {#if tags.length}<div class="min-w-44 flex-1"><CadCategoryPicker label="Tag" categories={tags} bind:value={tag} placeholder="Any tag" of={['contact', 'contacts']}/></div>{/if}
 </div>{/if}
 <div class="overflow-hidden rounded-2xl border">
  <label class="bg-muted/50 flex cursor-pointer items-center gap-2.5 border-b px-3 py-2 text-sm font-medium"><Checkbox checked={!!shown.length && on === shown.length} indeterminate={on > 0 && on < shown.length} disabled={!shown.length} onCheckedChange={tick => put(shown.map(p => p.key), tick)}/><span class="flex-1">Tick all {shown.length}</span><span class="label tabular-nums">{value.size} chosen</span></label>
  <div class="max-h-[40vh] overflow-y-auto">
   {#each shown.slice(0, limit) as p (p.key)}<label class="hover:bg-muted flex min-w-0 cursor-pointer items-center gap-2.5 border-b px-3 py-1.5 last:border-b-0"><Checkbox checked={value.has(p.key)} onCheckedChange={tick => put([p.key], tick)}/><span class="min-w-0 flex-1" translate="no"><span class="block truncate text-sm font-medium">{p.name}</span>{#if p.about}<span class="label block truncate text-xs">{p.about}</span>{/if}</span><span class="label shrink-0 text-xs tabular-nums" translate="no">{p.phone}</span></label>
   {:else}<p class="label px-3 py-6 text-center text-sm">Nobody matches your search.</p>{/each}
   {#if shown.length > limit}<div class="grid p-2"><Button type="button" size="sm" variant="ghost" onclick={() => limit += 200}>Show more ({shown.length - limit} left)</Button></div>{/if}
  </div>
 </div>
</div>
