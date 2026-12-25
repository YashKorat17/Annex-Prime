<script lang="ts">
	import { mode } from "mode-watcher";
	import { Toaster as Sonner, type ToasterProps as SonnerProps } from "svelte-sonner";
	import { Spinner } from '$lib/components/ui/spinner';
	import SuccessCheck from '$lib/components/general/SuccessCheck.svelte';
	import OctagonXIcon from '@lucide/svelte/icons/octagon-x';
	import InfoIcon from '@lucide/svelte/icons/info';
	import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';

	let { ...restProps }: SonnerProps = $props();

	// A message waits while the mouse is over it or a finger holds it. The library learns that this ended only from events on the
	// messages themselves, so it never does when the finger lifts elsewhere, the touch turns into a scroll, or a touch screen sends
	// "mouse over" and no "mouse out": every message then stayed on the page until it was closed by hand. So the page tells it: a
	// finger or button let go anywhere ends the hold, and a touch, or a press outside the messages, ends the "mouse over" too.
	function letGo(e: PointerEvent) {
		if (!e.isTrusted) return;
		for (const list of document.querySelectorAll('[data-sonner-toaster]')) {
			const inside = e.target instanceof Node && list.contains(e.target);
			if (!inside || e.type === 'pointercancel') list.dispatchEvent(new PointerEvent('pointerup', { bubbles: true }));
			if (!inside || e.pointerType === 'touch') setTimeout(() => list.dispatchEvent(new Event('dragend')), 400);
		}
	}
</script>

<svelte:window onpointerupcapture={letGo} onpointercancelcapture={letGo} />

<Sonner
	theme={mode.current}
	class="toaster group"
	style="--normal-bg: var(--color-popover); --normal-text: var(--color-popover-foreground); --normal-border: var(--color-border);"
	toastOptions={{
		classes: {
			toast: "cn-toast",
		},
	}}
	{...restProps}
>
	{#snippet loadingIcon()}
		<Spinner />
	{/snippet}
	{#snippet successIcon()}
		<SuccessCheck />
	{/snippet}
	{#snippet errorIcon()}
		<OctagonXIcon class="size-4" />
	{/snippet}
	{#snippet infoIcon()}
		<InfoIcon class="size-4" />
	{/snippet}
	{#snippet warningIcon()}
		<TriangleAlertIcon class="size-4" />
	{/snippet}
</Sonner>
