<script lang="ts">
 import { Pencil, Plus, Trash2 } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import type { ContactTag } from '$lib/types';
 // All the tags of the Contacts page: made, renamed and deleted here. Pressing one searches the page for the people who have it.
 // counts holds how many people on the page have each, by the tag's ID.
 let { store, open = $bindable(false), writable, counts, onfind }: { store: WorkspaceStore; open?: boolean; writable: boolean; counts: Map<string, number>; onfind: (name: string) => void } = $props();
 let name = $state(''); let busy = $state(false);
 let editing = $state(''); let renamed = $state(''); let removing = $state('');
 const people = (n: number) => `${n} ${n === 1 ? 'person' : 'people'}`;
 async function run(work: () => Promise<{ message: string }>, after: () => void) {
  if (busy) return;
  busy = true;
  try { toast.success((await work()).message); after(); } catch (e) { toast.error((e as Error).message); } finally { busy = false; }
 }
 const make = (e: SubmitEvent) => { e.preventDefault(); if (name.trim()) void run(() => store.saveContactTag(name), () => name = ''); };
 const rename = (e: SubmitEvent, t: ContactTag) => { e.preventDefault(); if (renamed.trim() === t.name) editing = ''; else if (renamed.trim()) void run(() => store.saveContactTag(renamed, t.id), () => editing = ''); };
</script>

<Dialog.Root bind:open onOpenChange={() => { editing = ''; removing = ''; }}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-md">
 <Dialog.Header><Dialog.Title>Tags</Dialog.Title><Dialog.Description>Words to find people by. Put them on anyone in the list, then search by them, also in a sentence.</Dialog.Description></Dialog.Header>
 {#if writable}<form class="flex gap-2" onsubmit={make}><Input class="min-w-0 flex-1" maxlength={40} autocomplete="off" aria-label="New tag" placeholder="Silver wholesaler" bind:value={name}/><Button type="submit" disabled={busy || !name.trim()}><Plus data-icon="inline-start"/>New tag</Button></form>{/if}
 {#if !store.contactTags.length}<p class="label rounded-lg border px-4 py-8 text-center">No tags yet.</p>
 {:else}<ul class="divide-y rounded-lg border">{#each store.contactTags as t (t.id)}{const n = $derived(counts.get(t.id) ?? 0)}<li class="flex min-w-0 items-center gap-1 px-3 py-1.5">
  {#if editing === t.id}<form class="flex min-w-0 flex-1 gap-2" onsubmit={e => rename(e, t)}><Input class="min-w-0 flex-1" maxlength={40} autocomplete="off" aria-label="Name" bind:value={renamed}/><Button type="submit" size="sm" disabled={busy || !renamed.trim()}>Save</Button><Button type="button" size="sm" variant="ghost" onclick={() => editing = ''}>Cancel</Button></form>
  {:else if removing === t.id}<p class="min-w-0 flex-1 text-sm">Delete this tag? It comes off everyone who has it.</p><Button size="sm" variant="ghost" onclick={() => removing = ''}>Keep</Button><Button size="sm" variant="destructive" disabled={busy} onclick={() => run(() => store.deleteContactTag(t), () => removing = '')}>Delete</Button>
  {:else}<button type="button" class="min-w-0 flex-1 truncate py-1 text-left text-sm font-medium hover:underline" translate="no" onclick={() => { open = false; onfind(t.name); }}>{t.name}</button><span class="label shrink-0">{people(n)}</span>
   {#if writable}<Button size="icon-sm" variant="ghost" aria-label={`Rename ${t.name}`} title="Rename" onclick={() => { removing = ''; editing = t.id; renamed = t.name; }}><Pencil/></Button><Button size="icon-sm" variant="ghost" class="text-destructive" aria-label={`Delete ${t.name}`} title="Delete" onclick={() => { editing = ''; removing = t.id; }}><Trash2/></Button>{/if}{/if}
 </li>{/each}</ul>{/if}
</Dialog.Content></Dialog.Root>
