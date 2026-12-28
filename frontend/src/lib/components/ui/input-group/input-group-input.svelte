<script lang="ts">
	import { Input } from "$lib/components/ui/input/index.js";
	import { cn } from "$lib/utils.js";
	import type { ComponentProps } from "svelte";

	let {
		ref = $bindable(null),
		value = $bindable(),
		class: className,
		...props
	}: ComponentProps<typeof Input> = $props();
</script>

<!-- As high as the inside of its box and with its corners: text inputs have a colour of their own here (app.css), which would otherwise
     cover the border. -->
<Input
	bind:ref
	data-slot="input-group-control"
	class={cn("h-full rounded-[calc(var(--radius-md)-1px)] border-0 bg-transparent shadow-none ring-0 focus-visible:ring-0 aria-invalid:ring-0 dark:bg-transparent flex-1", className)}
	bind:value
	{...props}
/>
