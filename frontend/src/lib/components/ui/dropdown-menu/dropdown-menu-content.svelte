<script lang="ts">
	import { DropdownMenu as DropdownMenuPrimitive } from "bits-ui";
	import { cn } from "$lib/utils.js";
	import { backCloses } from "$lib/backcloses";

	let { ref = $bindable(null), class: className, ...restProps }: DropdownMenuPrimitive.ContentProps = $props();
</script>

<DropdownMenuPrimitive.Portal>
	<DropdownMenuPrimitive.Content
		bind:ref
		data-slot="dropdown-menu-content"
		class={cn(
			"bg-popover/90 text-popover-foreground backdrop-blur-xl backdrop-saturate-150 ring-foreground/10 data-[state=open]:animate-in data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=open]:fade-in-0 data-[state=closed]:zoom-out-95 data-[state=open]:zoom-in-95 z-50 max-h-(--bits-dropdown-menu-content-available-height) min-w-48 origin-(--bits-dropdown-menu-content-transform-origin) overflow-x-hidden overflow-y-auto rounded-2xl p-1.5 shadow-xl ring-1 duration-100 outline-none",
			className
		)}
		{@attach backCloses}
		{...restProps}
	/>
</DropdownMenuPrimitive.Portal>
