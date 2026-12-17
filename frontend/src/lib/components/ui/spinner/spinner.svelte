<script lang="ts">
	import { cn } from "$lib/utils.js";
	import type { SVGAttributes } from "svelte/elements";

	let {
		class: className,
		role = "status",
		"aria-label": ariaLabel = "Loading",
		...restProps
	}: SVGAttributes<SVGSVGElement> = $props();

	// Eight spokes, the one at the top darkest and each before it lighter, turned a spoke at a time (apple-spin in app.css).
	const spokes = [1, 0.82, 0.66, 0.52, 0.4, 0.3, 0.24, 0.2];
</script>

<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" {role} aria-label={ariaLabel} class={cn("apple-spin size-4", className)} {...restProps}>
	{#each spokes as opacity, i (i)}<path d="M12 2.4v4.8" {opacity} transform={`rotate(${-45 * i} 12 12)`} />{/each}
</svg>
