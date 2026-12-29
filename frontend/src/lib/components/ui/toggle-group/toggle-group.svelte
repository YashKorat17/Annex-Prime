<script lang="ts" module>
	import { getContext, setContext } from "svelte";
	import { toggleVariants } from "$lib/components/ui/toggle/index.js";
	import type { VariantProps } from "tailwind-variants";

	type ToggleVariants = VariantProps<typeof toggleVariants>;

	interface ToggleGroupContext extends ToggleVariants {
		spacing?: number;
		orientation?: "horizontal" | "vertical";
		// One choice of a joined row: drawn as Apple's segmented control, a grey track with a white mark that slides to what is chosen.
		track?: boolean;
	}

	export function setToggleGroupCtx(props: ToggleGroupContext) {
		setContext("toggleGroup", props);
	}

	export function getToggleGroupCtx() {
		return getContext<Required<ToggleGroupContext>>("toggleGroup");
	}
</script>

<script lang="ts">
	import { ToggleGroup as ToggleGroupPrimitive } from "bits-ui";
	import { cn } from "$lib/utils.js";
	import { slideMark } from "$lib/slidemark";

	let {
		ref = $bindable(null),
		value = $bindable(),
		class: className,
		size = "default",
		spacing = 0,
		orientation = "horizontal",
		variant = "default",
		...restProps
	}: ToggleGroupPrimitive.RootProps &
		ToggleVariants & {
			spacing?: number;
			orientation?: "horizontal" | "vertical";
		} = $props();

	// A joined row of buttons (spacing 0) that is wider than the room it has wraps onto more lines. Wrapped, the joined
	// borders would leave square ends and missing left borders, so the buttons then stand apart (spacing 1), each with its
	// own border and corners. Without this, a row like an invoice's Type spilled over the field next to it (Tax).
	// `natural` is the row's width when joined, kept so the row joins again as soon as it fits.
	let wrapped = $state(false);
	let natural = 0;
	let counted = 0;
	$effect(() => {
		const el = ref as HTMLElement | null;
		const box = el?.parentElement;
		if (!el || !box || orientation === "vertical" || spacing !== 0) {
			wrapped = false;
			return;
		}
		const check = () => {
			const items = Array.from(el.children) as HTMLElement[];
			const need = items.reduce((s, x) => s + x.getBoundingClientRect().width, 0);
			const own = getComputedStyle(el);
			if (!wrapped || items.length !== counted) {
				natural = need + parseFloat(own.paddingLeft) + parseFloat(own.paddingRight);
				counted = items.length;
			}
			// A row given flex-nowrap (one that scrolls sideways) stays joined.
			if (own.flexWrap === "nowrap") {
				wrapped = false;
				return;
			}
			const cs = getComputedStyle(box);
			const room = box.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight);
			wrapped = items.length > 1 && natural > room + 0.5;
		};
		const ro = new ResizeObserver(check);
		ro.observe(box);
		ro.observe(el);
		const mo = new MutationObserver(check);
		mo.observe(el, { childList: true });
		check();
		return () => {
			ro.disconnect();
			mo.disconnect();
		};
	});
	let gap = $derived(wrapped ? 1 : spacing);
	let track = $derived(restProps.type === "single" && variant === "outline" && gap === 0 && orientation === "horizontal");

	setToggleGroupCtx({
		get variant() {
			return variant;
		},
		get size() {
			return size;
		},
		get spacing() {
			return gap;
		},
		get orientation() {
			return orientation;
		},
		get track() {
			return track;
		},
	});
</script>

<!--
Discriminated Unions + Destructing (required for bindable) do not
get along, so we shut typescript up by casting `value` to `never`.
-->
<ToggleGroupPrimitive.Root
	bind:value={value as never}
	bind:ref
	{orientation}
	data-slot="toggle-group"
	data-variant={variant}
	data-size={size}
	data-spacing={gap}
	data-wrapped={wrapped || undefined}
	style={`--gap: ${gap}`}
	class={cn(
		track ? "bg-accent rounded-2xl p-[3px]" : "rounded-2xl",
		"group/toggle-group flex w-fit max-w-full flex-row flex-wrap items-center gap-[--spacing(var(--gap))] data-vertical:flex-col data-vertical:items-stretch",
		className
	)}
	{@attach track && slideMark}
	{...restProps}
/>
