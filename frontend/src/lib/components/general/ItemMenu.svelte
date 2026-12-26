<script lang="ts">
 import { Ellipsis } from '@lucide/svelte';
 import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
 import type { MenuChoice, MenuList } from '$lib/rowmenu';
 // The "…" button of a tile or a row: the same choices its right-click menu has (TableMenu.svelte), for who does not know of that one.
 let {name,choices,class:style='hover:bg-muted'}:{name:string;choices:()=>MenuList;class?:string}=$props();
</script>

<DropdownMenu.Root>
 <DropdownMenu.Trigger class={`grid size-8 shrink-0 place-items-center rounded-md pointer-coarse:size-10 ${style}`} aria-label={`More for ${name}`}><Ellipsis class="size-4"/></DropdownMenu.Trigger>
 <DropdownMenu.Content align="end" class="min-w-52">{#each choices().filter((c):c is MenuChoice=>!!c) as c,i (i)}{#if c.separator&&i}<DropdownMenu.Separator/>{/if}<DropdownMenu.Item class="justify-start" variant={c.danger?'destructive':'default'} onSelect={()=>void c.run?.()}>{#if c.icon}<c.icon/>{/if}{c.label}</DropdownMenu.Item>{/each}</DropdownMenu.Content>
</DropdownMenu.Root>
