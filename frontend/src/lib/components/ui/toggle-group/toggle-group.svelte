<script lang="ts" module>
	import { getContext, setContext } from "svelte";
	import { toggleVariants } from "$lib/components/ui/toggle/index.js";
	import type { VariantProps } from "tailwind-variants";

	type ToggleVariants = VariantProps<typeof toggleVariants>;

	interface ToggleGroupContext extends ToggleVariants {
		spacing?: number;
		orientation?: "horizontal" | "vertical";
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
			if (!wrapped || items.length !== counted) {
				natural = need;
				counted = items.length;
			}
			// A row given flex-nowrap (one that scrolls sideways) stays joined.
			if (getComputedStyle(el).flexWrap === "nowrap") {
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
		"rounded-md data-[spacing=0]:data-[variant=outline]:shadow-xs group/toggle-group flex w-fit max-w-full flex-row flex-wrap items-center gap-[--spacing(var(--gap))] data-vertical:flex-col data-vertical:items-stretch",
		className
	)}
	{...restProps}
/>
