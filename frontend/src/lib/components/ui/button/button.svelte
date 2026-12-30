<script lang="ts" module>
	import { type VariantProps, tv } from "tailwind-variants";
	import { cn, type WithElementRef } from "$lib/utils.js";
	import type { HTMLAnchorAttributes, HTMLButtonAttributes } from "svelte/elements";

	export const buttonVariants = tv({
		base: "focus-visible:border-ring focus-visible:ring-ring/50 aria-invalid:ring-destructive/20 dark:aria-invalid:ring-destructive/40 aria-invalid:border-destructive dark:aria-invalid:border-destructive/50 rounded-md border border-transparent bg-clip-padding text-sm font-medium focus-visible:ring-3 aria-invalid:ring-3 [&_svg:not([class*='size-'])]:size-4 group/button inline-flex shrink-0 items-center justify-center whitespace-nowrap transition-all outline-none select-none disabled:pointer-events-none disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0",
		variants: {
			variant: {
				default: "bg-primary text-primary-foreground hover:bg-primary/85",
				outline: "border-input bg-background hover:bg-muted hover:text-foreground dark:bg-input/30 dark:border-input dark:hover:bg-input/50 aria-expanded:bg-muted aria-expanded:text-foreground",
				secondary: "bg-secondary text-secondary-foreground hover:bg-[color-mix(in_oklch,var(--secondary),var(--foreground)_5%)] aria-expanded:bg-secondary aria-expanded:text-secondary-foreground",
				ghost: "hover:bg-muted hover:text-foreground dark:hover:bg-muted/50 aria-expanded:bg-muted aria-expanded:text-foreground",
				destructive: "bg-destructive/10 hover:bg-destructive/20 focus-visible:ring-destructive/20 dark:focus-visible:ring-destructive/40 dark:bg-destructive/20 text-destructive focus-visible:border-destructive/40 dark:hover:bg-destructive/30",
				link: "text-primary underline-offset-4 hover:underline",
			},
			size: {
				default: "h-9 pointer-coarse:h-10 gap-1.5 px-2.5 has-data-[icon=inline-end]:pr-2 has-data-[icon=inline-start]:pl-2",
				xs: "h-6 pointer-coarse:h-8 gap-1 px-2 text-xs has-data-[icon=inline-end]:pr-1.5 has-data-[icon=inline-start]:pl-1.5 [&_svg:not([class*='size-'])]:size-3",
				sm: "h-8 pointer-coarse:h-9 gap-1 px-2.5 has-data-[icon=inline-end]:pr-1.5 has-data-[icon=inline-start]:pl-1.5",
				lg: "h-10 pointer-coarse:h-12 gap-1.5 px-2.5 has-data-[icon=inline-end]:pr-2 has-data-[icon=inline-start]:pl-2",
				icon: "size-9 pointer-coarse:size-10",
				"icon-xs": "size-6 pointer-coarse:size-8 [&_svg:not([class*='size-'])]:size-3",
				"icon-sm": "size-8 pointer-coarse:size-9",
				"icon-lg": "size-10 pointer-coarse:size-12",
			},
		},
		defaultVariants: {
			variant: "default",
			size: "default",
		},
	});

	// A page draws the same few kinds of button over and over: each kind's classes are put together once and kept.
	const known = new Map<string, string>();
	const classes = (variant: ButtonVariant, size: ButtonSize, more: ButtonProps["class"]) => {
		if (more && typeof more !== "string") return cn(buttonVariants({ variant, size }), more);
		const key = `${variant}|${size}|${more ?? ""}`;
		let c = known.get(key);
		if (c === undefined) {
			if (known.size > 500) known.clear();
			known.set(key, (c = cn(buttonVariants({ variant, size }), more)));
		}
		return c;
	};

	export type ButtonVariant = VariantProps<typeof buttonVariants>["variant"];
	export type ButtonSize = VariantProps<typeof buttonVariants>["size"];

	export type ButtonProps = WithElementRef<HTMLButtonAttributes> &
		WithElementRef<HTMLAnchorAttributes> & {
			variant?: ButtonVariant;
			size?: ButtonSize;
		};
</script>

<script lang="ts">
	let {
		class: className,
		variant = "default",
		size = "default",
		ref = $bindable(null),
		href = undefined,
		type = "button",
		disabled,
		children,
		...restProps
	}: ButtonProps = $props();

	// A button that waits turns its words into "Saving…" and is disabled meanwhile. It then shows the spinner alone
	// (data-busy, drawn by app.css as for a request under way), never those words beside it or in place of the spinner.
	// Only while disabled is it watched, so the many buttons of a page cost nothing.
	$effect(() => {
		const b = ref;
		if (!b || href || !disabled) return;
		const check = () => b.toggleAttribute("data-busy", /^\p{L}+ing\b[^]*…$/u.test(b.textContent?.trim() ?? ""));
		check();
		const watch = new MutationObserver(check);
		watch.observe(b, { childList: true, characterData: true, subtree: true });
		return () => {
			watch.disconnect();
			b.removeAttribute("data-busy");
		};
	});
</script>

{#if href}
	<a
		bind:this={ref}
		data-slot="button"
		class={classes(variant, size, className)}
		href={disabled ? undefined : href}
		aria-disabled={disabled}
		role={disabled ? "link" : undefined}
		tabindex={disabled ? -1 : undefined}
		{...restProps}
	>
		{@render children?.()}
	</a>
{:else}
	<button
		bind:this={ref}
		data-slot="button"
		class={classes(variant, size, className)}
		{type}
		{disabled}
		{...restProps}
	>
		{@render children?.()}
	</button>
{/if}
