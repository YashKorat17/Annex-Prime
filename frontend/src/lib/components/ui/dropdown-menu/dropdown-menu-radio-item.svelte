<script lang="ts">
	import { DropdownMenu as DropdownMenuPrimitive } from "bits-ui";
	import { Check } from "@lucide/svelte";
	import { cn } from "$lib/utils.js";
	import type { Snippet } from "svelte";

	let {
		ref = $bindable(null),
		class: className,
		children: label,
		...restProps
	}: Omit<DropdownMenuPrimitive.RadioItemProps, "children"> & { children?: Snippet } = $props();
</script>

<DropdownMenuPrimitive.RadioItem
	bind:ref
	data-slot="dropdown-menu-radio-item"
	class={cn(
		"data-highlighted:bg-muted data-highlighted:text-foreground relative flex cursor-pointer items-center gap-2 rounded-md py-1.5 pr-8 pl-2.5 text-sm outline-hidden select-none data-disabled:pointer-events-none data-disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4",
		className
	)}
	{...restProps}
>
	{#snippet children({ checked })}
		{@render label?.()}
		{#if checked}<Check class="absolute right-2.5" />{/if}
	{/snippet}
</DropdownMenuPrimitive.RadioItem>
