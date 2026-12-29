<script lang="ts">
	import { ToggleGroup as ToggleGroupPrimitive } from "bits-ui";
	import { type ToggleVariants, toggleVariants } from "$lib/components/ui/toggle/index.js";
	import { cn } from "$lib/utils.js";
	import { getToggleGroupCtx } from "./toggle-group.svelte";

	let {
		ref = $bindable(null),
		value = $bindable(),
		class: className,
		size,
		variant,
		...restProps
	}: ToggleGroupPrimitive.ItemProps & ToggleVariants = $props();

	const ctx = getToggleGroupCtx();
</script>

<ToggleGroupPrimitive.Item
	bind:ref
	data-slot="toggle-group-item"
	data-variant={ctx.variant || variant}
	data-size={ctx.size || size}
	data-spacing={ctx.spacing}
	class={cn(
		!ctx.track && "data-[state=on]:bg-muted group-data-[spacing=0]/toggle-group:rounded-none group-data-[spacing=0]/toggle-group:px-2 group-data-[spacing=0]/toggle-group:shadow-none group-data-[spacing=0]/toggle-group:has-data-[icon=inline-end]:pr-1.5 group-data-[spacing=0]/toggle-group:has-data-[icon=inline-start]:pl-1.5 group-data-horizontal/toggle-group:data-[spacing=0]:first:rounded-l-2xl group-data-vertical/toggle-group:data-[spacing=0]:first:rounded-t-2xl group-data-horizontal/toggle-group:data-[spacing=0]:last:rounded-r-2xl group-data-vertical/toggle-group:data-[spacing=0]:last:rounded-b-2xl shrink-0 focus:z-10 focus-visible:z-10 group-data-horizontal/toggle-group:data-[spacing=0]:data-[variant=outline]:border-l-0 group-data-vertical/toggle-group:data-[spacing=0]:data-[variant=outline]:border-t-0 group-data-horizontal/toggle-group:data-[spacing=0]:data-[variant=outline]:first:border-l group-data-vertical/toggle-group:data-[spacing=0]:data-[variant=outline]:first:border-t",
		toggleVariants({
			variant: ctx.track ? "default" : ctx.variant || variant,
			size: ctx.size || size,
		}),
		// In a track the mark behind the chosen one is the list's own (slidemark.ts, app.css); until it is there the item is white itself.
		ctx.track && "text-foreground/70 hover:text-foreground data-[state=on]:bg-background data-[state=on]:text-foreground h-[30px] min-w-8 shrink-0 px-3 hover:bg-transparent aria-pressed:bg-transparent focus-visible:z-10 data-[size=sm]:h-[26px] data-[size=lg]:h-[34px] pointer-coarse:h-[34px] pointer-coarse:data-[size=sm]:h-[30px]",
		// On its own line in a wrapped row, a label wider than the room breaks onto two lines instead of running out. Apart like that, the
		// chosen one is filled, as nothing joins it to the others.
		"group-data-wrapped/toggle-group:h-auto group-data-wrapped/toggle-group:max-w-full group-data-wrapped/toggle-group:min-h-8 group-data-wrapped/toggle-group:py-1 group-data-wrapped/toggle-group:whitespace-normal group-data-wrapped/toggle-group:data-[size=default]:min-h-9 group-data-wrapped/toggle-group:data-[size=lg]:min-h-10 group-data-wrapped/toggle-group:data-[state=on]:border-foreground group-data-wrapped/toggle-group:data-[state=on]:bg-foreground group-data-wrapped/toggle-group:data-[state=on]:text-background",
		className
	)}
	{value}
	{...restProps}
/>
