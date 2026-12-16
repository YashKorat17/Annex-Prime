<script lang="ts">
	// Menu button for Invoice and Payment pages: Print, Instant Print and Save PDF options with shortcut keys, and on an invoice or
	// retail bill its delivery slip (onSlip; Alt+Shift+D). If AnnexOne Desktop is not set up (no computer signed in for printing),
	// Instant Print is off.
	import { onMount } from 'svelte';
	import { Printer, Zap, FileDown, ChevronDown, Truck } from '@lucide/svelte';
	import { toast } from 'svelte-sonner';
	import { Button } from '$lib/components/ui/button';
	import * as DropdownMenu from '$lib/components/ui/dropdown-menu';

	let {
		onPrint,
		onInstant,
		onPdf,
		onSlip,
		slipLabel = 'Delivery slip',
		instantEnabled = false,
		instantDisabledReason = 'AnnexOne Desktop not set up',
		busy = false,
		pdfBusy = false,
		instantBusy = false,
		label = 'Print',
		variant = 'outline',
		size = 'default',
		class: className = ''
	}: {
		onPrint: () => void;
		onInstant: () => void;
		onPdf: () => void;
		onSlip?: () => void;
		slipLabel?: string;
		instantEnabled?: boolean;
		instantDisabledReason?: string;
		busy?: boolean;
		pdfBusy?: boolean;
		instantBusy?: boolean;
		label?: string;
		variant?: 'default' | 'outline' | 'secondary' | 'ghost';
		size?: 'default' | 'sm' | 'lg' | 'icon';
		class?: string;
	} = $props();

	function handlePrint() {
		if (busy || pdfBusy) return;
		onPrint();
	}

	function handleInstant() {
		if (!instantEnabled) {
			toast.error(`Instant Print is off: ${instantDisabledReason}`);
			return;
		}
		if (busy || instantBusy) return;
		onInstant();
	}

	function handlePdf() {
		if (busy || pdfBusy) return;
		onPdf();
	}

	function handleSlip() {
		if (busy || pdfBusy || !onSlip) return;
		onSlip();
	}

	function onWindowKeydown(e: KeyboardEvent) {
		const isCtrlOrMeta = e.ctrlKey || e.metaKey;

		// Alt+Shift+D -> Delivery slip
		if (onSlip && e.altKey && e.shiftKey && !isCtrlOrMeta && (e.code === 'KeyD' || e.key === 'D' || e.key === 'd')) {
			e.preventDefault();
			e.stopPropagation();
			handleSlip();
			return;
		}

		// Ctrl+Shift+S -> Save PDF (Alt+Shift+S puts the MCX Silver rate in a field, App.svelte)
		if (isCtrlOrMeta && e.shiftKey && !e.altKey && (e.code === 'KeyS' || e.key === 'S' || e.key === 's')) {
			e.preventDefault();
			e.stopPropagation();
			handlePdf();
			return;
		}
	}

	onMount(() => {
		const onGlobalInstant = (e: Event) => {
			if (e.defaultPrevented) return;
			e.preventDefault();
			handleInstant();
		};
		// The Print shortcut (Ctrl+P unless Settings → Printing changed it), from App.svelte.
		const onGlobalPrint = (e: Event) => {
			if (e.defaultPrevented) return;
			e.preventDefault();
			handlePrint();
		};
		window.addEventListener('annex:instant-print', onGlobalInstant);
		window.addEventListener('annex:print', onGlobalPrint);
		return () => { window.removeEventListener('annex:instant-print', onGlobalInstant); window.removeEventListener('annex:print', onGlobalPrint); };
	});
</script>

<svelte:window onkeydown={onWindowKeydown} />

<DropdownMenu.Root>
	<DropdownMenu.Trigger>
		{#snippet child({ props })}
			<Button {...props} {variant} {size} disabled={busy} type="button" class="gap-1.5 {className}">
				<Printer class="size-4" />
				<span>{label}</span>
				<ChevronDown class="size-3.5 opacity-70" />
			</Button>
		{/snippet}
	</DropdownMenu.Trigger>
	<DropdownMenu.Content align="end" class="min-w-56 p-1.5 shadow-lg">
		<DropdownMenu.Item onSelect={handlePrint} disabled={busy || pdfBusy} class="flex items-center justify-between gap-3 py-2">
			<div class="flex items-center gap-2">
				<Printer class="size-4 text-muted-foreground" />
				<span class="font-medium">{pdfBusy ? 'Preparing…' : 'Print'}</span>
			</div>
			<kbd class="rounded border bg-muted px-1.5 py-0.5 text-[11px] font-mono text-muted-foreground">Ctrl+P</kbd>
		</DropdownMenu.Item>

		<DropdownMenu.Item
			onSelect={handleInstant}
			disabled={busy || instantBusy || !instantEnabled}
			title={!instantEnabled ? instantDisabledReason : 'Print at once on AnnexOne Desktop'}
			class="flex items-center justify-between gap-3 py-2 {instantEnabled ? '' : 'opacity-60 cursor-not-allowed'}"
		>
			<div class="flex items-center gap-2">
				<Zap class="size-4 {instantEnabled ? 'text-amber-500' : 'text-muted-foreground'}" />
				<div class="flex items-center gap-1.5">
					<span class="font-medium">{instantBusy ? 'Sending…' : 'Instant Print'}</span>
					{#if !instantEnabled}
						<span class="rounded bg-muted px-1 text-[10px] text-muted-foreground font-normal">Off</span>
					{/if}
				</div>
			</div>
			<kbd class="rounded border bg-muted px-1.5 py-0.5 text-[11px] font-mono text-muted-foreground">Ctrl+Shift+P</kbd>
		</DropdownMenu.Item>

		<DropdownMenu.Separator />

		<DropdownMenu.Item onSelect={handlePdf} disabled={busy || pdfBusy} class="flex items-center justify-between gap-3 py-2">
			<div class="flex items-center gap-2">
				<FileDown class="size-4 text-muted-foreground" />
				<span class="font-medium">{pdfBusy ? 'Preparing…' : 'Save PDF'}</span>
			</div>
			<kbd class="rounded border bg-muted px-1.5 py-0.5 text-[11px] font-mono text-muted-foreground">Ctrl+Shift+S</kbd>
		</DropdownMenu.Item>

		{#if onSlip}
			<DropdownMenu.Separator />
			<DropdownMenu.Item onSelect={handleSlip} disabled={busy || pdfBusy} class="flex items-center justify-between gap-3 py-2">
				<div class="flex items-center gap-2">
					<Truck class="size-4 text-muted-foreground" />
					<span class="font-medium">{slipLabel}</span>
				</div>
				<kbd class="rounded border bg-muted px-1.5 py-0.5 text-[11px] font-mono text-muted-foreground">Alt+Shift+D</kbd>
			</DropdownMenu.Item>
		{/if}
	</DropdownMenu.Content>
</DropdownMenu.Root>
