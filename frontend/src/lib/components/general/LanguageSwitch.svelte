<script lang="ts">
 // The app's language for this device: English, Hindi or Gujarati (lib/i18n.svelte.ts). menu: a small button with the three
 // in a menu (sidebar, site header, shop); buttons: the three side by side (Settings, sign-in). Each name is written in its own
 // language, so none of it is translated (translate="no").
 import { Languages, Check } from '@lucide/svelte';
 import { Spinner } from '$lib/components/ui/spinner';
 import { toast } from 'svelte-sonner';
 import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
 import { cn } from '$lib/utils';
 import { lang, languages, setLang, type Lang } from '$lib/i18n.svelte';
 let { variant = 'menu', label = false, class: className = '' }: { variant?: 'menu' | 'buttons'; label?: boolean; class?: string } = $props();
 const current = $derived(languages.find(l => l.code === lang.code) ?? languages[0]);
 async function choose(code: Lang) {
  if (code === lang.code) return;
  try { await setLang(code); }
  catch { toast.error('The language could not load. Check the connection and try again.'); }
 }
</script>

{#if variant === 'buttons'}
 <div class={cn('flex flex-wrap gap-2', className)} role="radiogroup" aria-label="Language" translate="no">
  {#each languages as l (l.code)}
   <button type="button" role="radio" aria-checked={lang.code === l.code} onclick={() => choose(l.code)} disabled={lang.loading}
    class={cn('inline-flex min-h-10 items-center gap-2 rounded-md border px-3.5 text-sm font-medium transition-colors hover:bg-muted', lang.code === l.code && 'border-black bg-black text-white hover:bg-black')}>
    {l.name}{#if l.code !== 'en'}<span class={cn('text-xs', lang.code === l.code ? 'text-white/70' : 'text-muted-foreground')}>{l.english}</span>{/if}
   </button>
  {/each}
 </div>
{:else}
 <DropdownMenu.Root>
  <DropdownMenu.Trigger class={cn('inline-flex h-9 shrink-0 items-center gap-1.5 rounded-md px-2 text-sm text-muted-foreground hover:bg-muted hover:text-foreground pointer-coarse:h-11', className)} aria-label={`Language: ${current.english}`} title={`Language: ${current.english}`}>
   {#if lang.loading}<Spinner class="size-4"/>{:else}<Languages class="size-4"/>{/if}{#if label}<span translate="no">{current.name}</span>{/if}
  </DropdownMenu.Trigger>
  <DropdownMenu.Content align="end" class="min-w-44 p-1.5">
   {#each languages as l (l.code)}
    <DropdownMenu.Item onSelect={() => choose(l.code)} class="flex items-center justify-between gap-3 py-2">
     <span translate="no">{l.name}{#if l.code !== 'en'}<span class="ml-1.5 text-xs text-muted-foreground">{l.english}</span>{/if}</span>{#if lang.code === l.code}<Check class="size-4"/>{/if}
    </DropdownMenu.Item>
   {/each}
  </DropdownMenu.Content>
 </DropdownMenu.Root>
{/if}
