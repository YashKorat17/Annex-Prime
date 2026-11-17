<script lang="ts" generics="T">
 // Right-click a row (long-press on a phone) for its actions in a shadcn context menu. Each row inside is marked data-menu={i}, its
 // index in rows; anywhere else the browser keeps its own menu. One menu serves the whole table, so a long list costs nothing extra.
 import type { Snippet } from 'svelte';
 import * as ContextMenu from '$lib/components/ui/context-menu';
 import { go } from '$lib/router.svelte';
 import type { MenuChoice, MenuList } from '$lib/rowmenu';
 let { rows, menu, children, class: className }: { rows: readonly T[]; menu: (row: T) => MenuList; children: Snippet; class?: string } = $props();
 let choices = $state<MenuChoice[]>([]);
 // Capture runs before the menu opens: a click off a row (a heading, the empty space) leaves the menu off, so the browser's shows.
 // On pointerdown too, for a phone's long-press, which the menu times from there.
 function pick(e: MouseEvent) {
  const i = Number((e.target as Element).closest<HTMLElement>('[data-menu]')?.dataset.menu ?? -1);
  choices = i >= 0 && i < rows.length ? menu(rows[i]).filter((c): c is MenuChoice => !!c) : [];
 }
 const choose = (c: MenuChoice) => { if (c.run) void c.run(); else if (c.href?.startsWith('tel:')) location.href = c.href; else if (c.href) go(c.href); };
</script>

<ContextMenu.Root>
 <ContextMenu.Trigger class={className} disabled={!choices.length} oncontextmenucapture={pick} onpointerdowncapture={pick}>{@render children()}</ContextMenu.Trigger>
 <ContextMenu.Content class="no-print">
  {#each choices as c, i (i)}
   {#if c.separator && i}<ContextMenu.Separator/>{/if}
   <ContextMenu.Item variant={c.danger ? 'destructive' : 'default'} disabled={!!c.disabled} title={typeof c.disabled === 'string' ? c.disabled : undefined} onSelect={() => choose(c)}>{#if c.icon}<c.icon/>{/if}{c.label}</ContextMenu.Item>
  {/each}
 </ContextMenu.Content>
</ContextMenu.Root>
