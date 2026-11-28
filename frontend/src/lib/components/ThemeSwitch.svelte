<script lang="ts">
 // Night mode for this device (lib/theme.svelte.ts): Light, Dark, or as the device is set. menu: a small button with the three
 // in a menu (sidebar, sign-in page); buttons: the three side by side (Settings).
 import { Check, Monitor, Moon, Sun } from '@lucide/svelte';
 import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
 import { cn } from '$lib/utils';
 import { setTheme, theme, type Theme } from '$lib/theme.svelte';
 let { variant = 'menu', class: className = '' }: { variant?: 'menu' | 'buttons'; class?: string } = $props();
 const modes: { mode: Theme; label: string; icon: typeof Sun }[] = [{ mode: 'light', label: 'Light', icon: Sun }, { mode: 'dark', label: 'Night', icon: Moon }, { mode: 'system', label: 'As the device', icon: Monitor }];
 const current = $derived(modes.find(m => m.mode === theme.mode) ?? modes[0]);
</script>

{#if variant === 'buttons'}
 <div class={cn('flex flex-wrap gap-2', className)} role="radiogroup" aria-label="Night mode">
  {#each modes as m (m.mode)}
   <button type="button" role="radio" aria-checked={theme.mode === m.mode} onclick={() => setTheme(m.mode)}
    class={cn('inline-flex min-h-10 items-center gap-2 rounded-md border px-3.5 text-sm font-medium transition-colors hover:bg-muted', theme.mode === m.mode && 'border-primary bg-primary text-primary-foreground hover:bg-primary')}>
    <m.icon class="size-4"/>{m.label}
   </button>
  {/each}
 </div>
{:else}
 <DropdownMenu.Root>
  <DropdownMenu.Trigger class={cn('inline-flex h-9 shrink-0 items-center gap-1.5 rounded-md px-2 text-sm text-muted-foreground hover:bg-muted hover:text-foreground pointer-coarse:h-11', className)} aria-label={`Night mode: ${current.label}`} title={`Night mode: ${current.label}`}>
   <current.icon class="size-4"/>
  </DropdownMenu.Trigger>
  <DropdownMenu.Content align="end" class="min-w-44 p-1.5">
   {#each modes as m (m.mode)}
    <DropdownMenu.Item onSelect={() => setTheme(m.mode)} class="flex items-center justify-between gap-3 py-2"><span class="flex items-center gap-2"><m.icon class="size-4"/>{m.label}</span>{#if theme.mode === m.mode}<Check class="size-4"/>{/if}</DropdownMenu.Item>
   {/each}
  </DropdownMenu.Content>
 </DropdownMenu.Root>
{/if}
