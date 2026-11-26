<script lang="ts">
 import { X } from '@lucide/svelte';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import type { ERPRecord } from '$lib/types';
 // A process step's group: the employees it is given to, as chips that come off with ×, and a list to add one more. value: their IDs; an
 // ID no longer among employees (removed, or of another metal) still shows, so saving never drops it unseen. onchange: after each change.
 let { employees, value = $bindable([]), label = 'the group', compact = false, disabled = false, onchange }: { employees: ERPRecord[]; value?: string[]; label?: string; compact?: boolean; disabled?: boolean; onchange?: (ids: string[]) => void } = $props();
 const name = (id: string) => employees.find(e => e.id === id)?.name ?? 'A removed employee';
 function set(ids: string[]) { value = ids; onchange?.(ids); }
 function add(box: HTMLSelectElement) { const id = box.value; box.value = ''; if (id && !value.includes(id)) set([...value, id]); }
</script>
<div class="flex flex-wrap items-center gap-1">
 {#each value as id (id)}<span class="inline-flex max-w-full items-center gap-1 rounded-full border bg-white py-0.5 pr-0.5 pl-2 text-xs font-medium"><span class="truncate">{name(id)}</span>{#if !disabled}<button type="button" class="rounded-full p-0.5 text-muted-foreground hover:bg-muted hover:text-black" aria-label={`Take ${name(id)} off ${label}`} onclick={() => set(value.filter(x => x !== id))}><X class="size-3"/></button>{/if}</span>{/each}
 {#if !disabled}<NativeSelect class={compact ? 'min-w-32 text-xs' : 'min-w-40'} size={compact ? 'sm' : 'default'} aria-label={`Add an employee to ${label}`} onchange={e => add(e.currentTarget)}>
  <option value="">{value.length ? '+ Add employee' : 'Give to employees…'}</option>
  {#each employees.filter(e => !value.includes(e.id)) as e (e.id)}<option value={e.id}>{e.name}</option>{/each}
 </NativeSelect>{:else if !value.length}<span class="label">Not given</span>{/if}
</div>
