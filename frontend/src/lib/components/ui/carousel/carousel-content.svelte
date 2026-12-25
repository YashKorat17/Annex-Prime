<script lang="ts">
	import emblaCarouselSvelte from "embla-carousel-svelte";
	import { fromAction } from "svelte/attachments";
	import { cn, type WithElementRef } from "$lib/utils.js";
	import { getEmblaContext } from "./context.js";
	import type { HTMLAttributes } from "svelte/elements";

	let {
		ref = $bindable(null),
		class: className,
		children,
		...restProps
	}: WithElementRef<HTMLAttributes<HTMLDivElement>> = $props();

	const emblaCtx = getEmblaContext("<Carousel.Content/>");
	// The carousel says it is ready with an event of its own, which the types of a div do not know: it is spread onto it.
	const ready = { onemblaInit: emblaCtx.onInit };
</script>

<div
	data-slot="carousel-content"
	class="overflow-hidden"
	{@attach fromAction(emblaCarouselSvelte, () => ({
		options: {
			container: "[data-embla-container]",
			slides: "[data-embla-slide]",
			...emblaCtx.options,
			axis: (emblaCtx.orientation === "horizontal" ? "x" : "y") as "x" | "y",
		},
		plugins: emblaCtx.plugins,
	}))}
	{...ready}
>
	<div
		bind:this={ref}
		class={cn(
			"flex",
			emblaCtx.orientation === "horizontal" ? "-ms-4" : "-mt-4 flex-col",
			className
		)}
		data-embla-container=""
		{...restProps}
	>
		{@render children?.()}
	</div>
</div>
