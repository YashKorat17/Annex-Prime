<script lang="ts">
 import { Check, Plus } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { badgeVariants } from '$lib/components/ui/badge';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // The tags of one person on the Contacts page (contact_tags.rs): press one to put it on or take it off. Typing narrows them, and
 // a word that is no tag yet can be made one there. value holds the IDs of those that are on.
 let { store, value = $bindable([]) }: { store: WorkspaceStore; value?: string[] } = $props();
 let typed = $state(''); let busy = $state(false);
 let word = $derived(typed.trim().replace(/\s+/g, ' ')); let low = $derived(word.toLowerCase());
 let same = $derived(store.contactTags.find(t => t.name.toLowerCase() === low));
 let shown = $derived(store.contactTags.filter(t => t.name.toLowerCase().includes(low)));
 const toggle = (id: string) => { value = value.includes(id) ? value.filter(x => x !== id) : [...value, id]; };
 // Enter takes the tag typed in full, or makes it. The box may stand in a form, which Enter must not send.
 async function take() {
  if (!word || busy) return;
  if (same) { if (!value.includes(same.id)) toggle(same.id); typed = ''; return; }
  busy = true;
  try { const made = (await store.saveContactTag(word)).data; value = [...value, made.id]; typed = ''; }
  catch (e) { toast.error((e as Error).message); } finally { busy = false; }
 }
</script>

<div class="grid gap-2">
 <Input maxlength={40} autocomplete="off" aria-label="Search a tag, or type a new one" placeholder="Search a tag, or type a new one" bind:value={typed} onkeydown={e => { if (e.key === 'Enter') { e.preventDefault(); void take(); } }}/>
 {#if word && !same}<Button type="button" size="sm" variant="outline" class="max-w-full justify-self-start" disabled={busy} onclick={take}><Plus data-icon="inline-start"/><span>New tag</span><span class="truncate" translate="no">{word}</span></Button>{/if}
 {#if shown.length}<div class="flex max-h-48 flex-wrap gap-1.5 overflow-y-auto" translate="no">{#each shown as t (t.id)}{const on = $derived(value.includes(t.id))}<button type="button" aria-pressed={on} class={[badgeVariants({ variant: on ? 'default' : 'outline' }), 'h-7 max-w-full cursor-pointer px-2.5']} onclick={() => toggle(t.id)}>{#if on}<Check/>{/if}<span class="truncate">{t.name}</span></button>{/each}</div>
 {:else if !word}<p class="label">No tags yet. Type one above, such as Silver wholesaler or Gives credit.</p>{/if}
</div>
