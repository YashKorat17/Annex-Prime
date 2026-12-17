<script lang="ts">
 import * as Popover from '$lib/components/ui/popover';
 import { Input } from '$lib/components/ui/input';
 import { History } from '@lucide/svelte';
 import { money, dateLabel } from '$lib/types';
 import { matchBuyers, type RetailBuyer } from '$lib/retailbuyers';
 // A retail bill's buyer name or phone box that remembers the counter's earlier buyers (lib/retailbuyers.ts): as the
 // name or number is typed, the buyers billed before who match drop down under it; ↑ ↓ and Enter (or a tap) pick one,
 // which fills the whole buyer (name, phones, city) through onpick. Esc closes the list and keeps what is typed.
 let { value = $bindable(''), buyers, onpick, oninput, readonly = false, type = 'text', inputmode, required = false, maxlength, placeholder }: { value?: string; buyers: RetailBuyer[]; onpick: (b: RetailBuyer) => void; oninput?: (e: Event) => void; readonly?: boolean; type?: 'text' | 'tel'; inputmode?: 'text' | 'tel'; required?: boolean; maxlength?: number; placeholder?: string } = $props();
 let open = $state(false), active = $state(0), typed = $state(false);
 let anchor = $state<HTMLElement | null>(null);
 // Suggestions follow only what the person types here, not a value filled in from a pick.
 let shown = $derived(typed && !readonly ? matchBuyers(buyers, value ?? '') : []);
 // A list of one buyer who is exactly what is typed already says nothing new.
 let useful = $derived(shown.length > 0 && !(shown.length === 1 && [shown[0].name.toLowerCase(), ...shown[0].phones].includes((value ?? '').trim().toLowerCase())));
 $effect(() => { if (!useful) open = false; });
 function pick(b: RetailBuyer) { open = false; typed = false; onpick(b); }
 function keydown(e: KeyboardEvent) {
  if (!open || !useful) { if (e.key === 'ArrowDown' && useful) { open = true; active = 0; e.preventDefault(); } return; }
  if (e.key === 'ArrowDown') { active = (active + 1) % shown.length; e.preventDefault(); }
  else if (e.key === 'ArrowUp') { active = (active - 1 + shown.length) % shown.length; e.preventDefault(); }
  else if (e.key === 'Enter' && !e.altKey && !e.ctrlKey && !e.metaKey) { e.preventDefault(); e.stopPropagation(); pick(shown[active]); }
  else if (e.key === 'Escape') { open = false; e.stopPropagation(); }
 }
</script>

<div bind:this={anchor} class="relative">
 <Input {type} {inputmode} {required} {maxlength} {placeholder} {readonly} bind:value autocomplete="off" role="combobox" aria-expanded={open} aria-autocomplete="list"
  oninput={e => { typed = true; active = 0; open = true; oninput?.(e); }}
  onkeydown={keydown} onblur={() => setTimeout(() => open = false, 120)}/>
</div>
<Popover.Root bind:open={() => open && useful, v => open = v}>
 <Popover.Content customAnchor={anchor} align="start" side="bottom" sideOffset={4} trapFocus={false}
  onOpenAutoFocus={e => e.preventDefault()} onCloseAutoFocus={e => e.preventDefault()}
  onInteractOutside={e => { if (anchor?.contains(e.target as Node)) e.preventDefault(); }}
  class="w-(--bits-floating-anchor-width) min-w-64 gap-0 p-1">
  <p class="label flex items-center gap-1.5 px-2 pt-1 pb-1.5 text-xs"><History class="size-3.5"/>Earlier buyers</p>
  <ul role="listbox" aria-label="Earlier buyers" class="grid max-h-72 overflow-y-auto">
   {#each shown as b, i (b.key)}
    <li role="option" aria-selected={i === active}>
     <button type="button" tabindex="-1" class={['grid w-full gap-0.5 rounded-sm px-2 py-1.5 text-left', i === active ? 'bg-accent text-accent-foreground' : 'hover:bg-muted']}
      onmousedown={e => e.preventDefault()} onmouseenter={() => active = i} onclick={() => pick(b)}>
      <span class="flex items-baseline justify-between gap-2"><span class="truncate font-medium" translate="no">{b.name}</span>{#if b.owesPaise}<span class="shrink-0 text-xs font-medium text-red-700 tabular-nums">{money(b.owesPaise)} due</span>{/if}</span>
      <span class="label truncate text-xs" translate="no">{[b.phones.join(', '), [b.city, b.state].filter(Boolean).join(', ')].filter(Boolean).join(' · ')}</span>
      <span class="label text-xs">{b.bills} bill{b.bills === 1 ? '' : 's'} · last {dateLabel(b.last)}</span>
     </button>
    </li>
   {/each}
  </ul>
 </Popover.Content>
</Popover.Root>
