<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import {
    Printer,
    Laptop,
    Radio,
    CheckCircle2,
    XCircle,
    Trash2,
    Star,
    RefreshCw,
    Zap,
    Settings2,
    Layers,
    Clock,
    Server,
    ExternalLink
  } from '@lucide/svelte';
  import { toast } from 'svelte-sonner';
  import { Button } from '$lib/components/ui/button';
  import {
    getPrintingDevices,
    setDefaultPrintingDevice,
    deletePrintingDevice,
    submitPrintJob,
    getPrintingLayouts
  } from '$lib/api';
  import type { PrintingDevice, PrintingLayout } from '$lib/types';

  let devices = $state<PrintingDevice[]>([]);
  let layouts = $state<PrintingLayout[]>([]);
  let loading = $state(true);
  let busy = $state('');
  let pollTimer: ReturnType<typeof setInterval> | null = null;

  async function loadData() {
    try {
      const [devRes, layRes] = await Promise.all([
        getPrintingDevices(),
        getPrintingLayouts().catch(() => ({ data: [] }))
      ]);
      devices = devRes.data || [];
      layouts = layRes.data || [];
    } catch (e) {
      console.error('Failed to load printing devices:', e);
    } finally {
      loading = false;
    }
  }

  onMount(() => {
    loadData();
    pollTimer = setInterval(loadData, 8000);
  });

  onDestroy(() => {
    if (pollTimer) clearInterval(pollTimer);
  });

  const onlineCount = $derived(devices.filter(d => d.online).length);
  const defaultDevice = $derived(devices.find(d => d.isDefault) || devices[0]);

  async function makeDefault(dev: PrintingDevice, printerName?: string) {
    busy = `def-${dev.id}`;
    try {
      await setDefaultPrintingDevice(dev.id, printerName || dev.defaultPrinter);
      toast.success(`${dev.name} set as default printing device`);
      await loadData();
    } catch (e) {
      toast.error((e as Error).message);
    } finally {
      busy = '';
    }
  }

  async function removeDevice(dev: PrintingDevice) {
    if (!confirm(`Remove "${dev.name}" from printing devices?`)) return;
    busy = `del-${dev.id}`;
    try {
      await deletePrintingDevice(dev.id);
      toast.success(`${dev.name} removed`);
      await loadData();
    } catch (e) {
      toast.error((e as Error).message);
    } finally {
      busy = '';
    }
  }

  async function testPrint(dev: PrintingDevice) {
    busy = `test-${dev.id}`;
    try {
      const res = await submitPrintJob({
        deviceId: dev.id,
        printerName: dev.defaultPrinter,
        type: 'receipt',
        title: 'AnnexPrime One-Click Test Page',
        autoPrint: true,
        data: {
          header: { title: 'AnnexPrime Test Print' },
          items: [
            { name: 'Hardware Connection', qty: 1, price: 'OK' },
            { name: 'SSE Real-time Stream', qty: 1, price: 'Active' },
            { name: 'Target Device', qty: 1, price: dev.name }
          ],
          totals: [{ label: 'Status', value: 'Ready for One-Click Print', bold: true }]
        }
      });
      toast.success(res.message || 'Test print sent via SSE!');
    } catch (e) {
      toast.error((e as Error).message);
    } finally {
      busy = '';
    }
  }

  const when = (at?: string) => {
    if (!at || at.startsWith('0001')) return 'Never';
    return new Intl.DateTimeFormat('en-IN', {
      day: '2-digit',
      month: 'short',
      hour: '2-digit',
      minute: '2-digit',
      second: '2-digit'
    }).format(new Date(at));
  };
</script>

<div class="grid gap-6">
  <!-- Status & Connection Summary Card -->
  <section class="rounded-xl border border-border bg-white p-5 shadow-xs">
    <div class="flex flex-wrap items-center justify-between gap-4">
      <div class="flex items-center gap-3">
        <div class="grid size-10 place-items-center rounded-lg bg-black text-white">
          <Printer class="size-5" />
        </div>
        <div>
          <h2 class="text-base font-semibold text-black">AnnexPrime Desktop Printing Application</h2>
          <p class="text-xs text-muted-foreground mt-0.5">
            Real-time SSE event pipeline connects desktop hardware printers directly to AnnexPrime cloud
          </p>
        </div>
      </div>

      <div class="flex items-center gap-3">
        <div class="flex items-center gap-2 rounded-full border px-3 py-1 text-xs font-medium {onlineCount > 0 ? 'bg-emerald-50 border-emerald-200 text-emerald-700' : 'bg-amber-50 border-amber-200 text-amber-700'}">
          <span class="size-2 rounded-full {onlineCount > 0 ? 'bg-emerald-500 animate-pulse' : 'bg-amber-500'}"></span>
          {onlineCount} {onlineCount === 1 ? 'Device Online' : 'Devices Online'}
        </div>
        <Button variant="outline" size="sm" onclick={loadData} disabled={loading}>
          <RefreshCw class="size-3.5 {loading ? 'animate-spin' : ''}" />
          Refresh
        </Button>
      </div>
    </div>

    <!-- Quick Info Banner -->
    <div class="mt-4 grid gap-3 rounded-lg bg-muted/40 p-3 text-xs sm:grid-cols-3">
      <div class="flex items-start gap-2">
        <Radio class="size-4 shrink-0 text-black mt-0.5" />
        <div>
          <span class="font-medium text-black">1. SSE Stream Protocol</span>
          <p class="text-muted-foreground mt-0.5">Desktop agent connects to <code>/api/printing/stream</code> with instant job delivery.</p>
        </div>
      </div>
      <div class="flex items-start gap-2">
        <Zap class="size-4 shrink-0 text-black mt-0.5" />
        <div>
          <span class="font-medium text-black">2. Instant One-Click Print</span>
          <p class="text-muted-foreground mt-0.5">Bills, receipts, and barcode tags print silently without browser print dialogs.</p>
        </div>
      </div>
      <div class="flex items-start gap-2">
        <Layers class="size-4 shrink-0 text-black mt-0.5" />
        <div>
          <span class="font-medium text-black">3. Layouts & Templates</span>
          <p class="text-muted-foreground mt-0.5">Jewellery tags (50×25mm), POS thermal (80mm/58mm), and GST invoices.</p>
        </div>
      </div>
    </div>
  </section>

  <!-- Connected Printing Devices List -->
  <section class="grid gap-4">
    <div class="flex items-center justify-between">
      <div>
        <h3 class="text-sm font-semibold text-black">Connected Printing Devices ({devices.length})</h3>
        <p class="text-xs text-muted-foreground">Select a default computer and hardware printer for One-Click printing</p>
      </div>
    </div>

    {#if loading && devices.length === 0}
      <div class="rounded-xl border bg-white p-8 text-center text-sm text-muted-foreground">
        <RefreshCw class="mx-auto size-6 animate-spin text-muted-foreground mb-2" />
        Checking for connected devices...
      </div>
    {:else if devices.length === 0}
      <div class="rounded-xl border border-dashed bg-white p-8 text-center">
        <Laptop class="mx-auto size-8 text-muted-foreground/60 mb-2" />
        <h4 class="text-sm font-medium text-black">No Printing Devices Connected Yet</h4>
        <p class="text-xs text-muted-foreground max-w-md mx-auto mt-1 mb-4">
          Launch <b>AnnexPrime Printing</b> desktop application on your computer. It will connect automatically via SSE and show up here.
        </p>
        <div class="inline-flex items-center gap-2 rounded-md bg-muted px-3 py-1.5 text-xs text-muted-foreground">
          <Server class="size-3.5 text-black" />
          Stream target: <code class="font-semibold text-black">/api/printing/stream</code>
        </div>
      </div>
    {:else}
      <div class="grid gap-4">
        {#each devices as dev (dev.id)}
          <div class="overflow-hidden rounded-xl border bg-white shadow-2xs transition-all {dev.isDefault ? 'border-black ring-1 ring-black/10' : 'border-border'}">
            <!-- Device Header -->
            <div class="flex flex-wrap items-center justify-between gap-3 border-b border-border/70 bg-muted/20 px-4 py-3">
              <div class="flex items-center gap-3">
                <div class="grid size-8 place-items-center rounded-md {dev.online ? 'bg-emerald-100 text-emerald-800' : 'bg-muted text-muted-foreground'}">
                  <Laptop class="size-4" />
                </div>
                <div>
                  <div class="flex items-center gap-2">
                    <span class="text-sm font-semibold text-black">{dev.name}</span>
                    {#if dev.isDefault}
                      <span class="inline-flex items-center gap-1 rounded bg-black px-2 py-0.5 text-[10px] font-medium text-white">
                        <Star class="size-2.5 fill-white" />
                        Default Device
                      </span>
                    {/if}
                    <span class="inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[10px] font-medium {dev.online ? 'bg-emerald-50 text-emerald-700 border border-emerald-200' : 'bg-gray-100 text-gray-600'}">
                      <span class="size-1.5 rounded-full {dev.online ? 'bg-emerald-500 animate-pulse' : 'bg-gray-400'}"></span>
                      {dev.online ? 'Online' : 'Offline'}
                    </span>
                  </div>
                  <div class="text-[11px] text-muted-foreground mt-0.5 flex flex-wrap items-center gap-3">
                    <span>IP: {dev.ip || 'Local'}</span>
                    <span>•</span>
                    <span>OS: {dev.os || 'Windows'}</span>
                    <span>•</span>
                    <span>Last Seen: {when(dev.lastSeen)}</span>
                  </div>
                </div>
              </div>

              <!-- Action buttons -->
              <div class="flex items-center gap-2">
                {#if !dev.isDefault}
                  <Button
                    variant="outline"
                    size="sm"
                    class="h-7 text-xs"
                    disabled={busy === `def-${dev.id}`}
                    onclick={() => makeDefault(dev)}
                  >
                    <Star class="size-3 text-muted-foreground" />
                    Set Default
                  </Button>
                {/if}
                <Button
                  variant="outline"
                  size="sm"
                  class="h-7 text-xs"
                  disabled={busy === `test-${dev.id}` || !dev.online}
                  onclick={() => testPrint(dev)}
                  title={dev.online ? 'Send instant test print' : 'Device is currently offline'}
                >
                  <Zap class="size-3 text-black" />
                  {busy === `test-${dev.id}` ? 'Sending…' : 'Test Print'}
                </Button>
                <Button
                  variant="ghost"
                  size="sm"
                  class="size-7 p-0 text-muted-foreground hover:text-destructive"
                  onclick={() => removeDevice(dev)}
                  title="Remove device"
                >
                  <Trash2 class="size-3.5" />
                </Button>
              </div>
            </div>

            <!-- Hardware Printers on this Device -->
            <div class="p-4">
              <div class="mb-2 flex items-center justify-between">
                <span class="text-xs font-medium text-black">Hardware Printers Detected ({dev.printers?.length || 0}):</span>
                <span class="text-[11px] text-muted-foreground">Select default printer to receive One-Click jobs</span>
              </div>

              {#if !dev.printers || dev.printers.length === 0}
                <p class="text-xs text-muted-foreground italic">No local printers reported by this device yet.</p>
              {:else}
                <div class="grid gap-2 sm:grid-cols-2">
                  {#each dev.printers as printer (printer.name)}
                    {@const isChosen = (dev.defaultPrinter === printer.name) || (!dev.defaultPrinter && printer.isDefault)}
                    <div
                      class="flex items-center justify-between rounded-lg border p-2.5 transition-all {isChosen ? 'border-black bg-muted/10 ring-1 ring-black/5' : 'border-border/70 hover:border-border'}"
                    >
                      <div class="flex items-center gap-2.5 min-w-0">
                        <Printer class="size-4 shrink-0 {isChosen ? 'text-black' : 'text-muted-foreground'}" />
                        <div class="min-w-0">
                          <p class="text-xs font-medium text-black truncate" title={printer.name}>{printer.name}</p>
                          <div class="flex items-center gap-1.5 text-[10px] text-muted-foreground">
                            <span class="capitalize">{printer.kind || 'Standard'}</span>
                            {#if printer.status}
                              <span>•</span>
                              <span>{printer.status}</span>
                            {/if}
                          </div>
                        </div>
                      </div>

                      <div>
                        {#if isChosen}
                          <span class="inline-flex items-center gap-1 rounded bg-black px-1.5 py-0.5 text-[9px] font-medium text-white">
                            <CheckCircle2 class="size-2.5" />
                            Default
                          </span>
                        {:else}
                          <Button
                            variant="ghost"
                            size="sm"
                            class="h-6 text-[10px] px-2 text-muted-foreground hover:text-black"
                            onclick={() => makeDefault(dev, printer.name)}
                          >
                            Set Default
                          </Button>
                        {/if}
                      </div>
                    </div>
                  {/each}
                </div>
              {/if}
            </div>
          </div>
        {/each}
      </div>
    {/if}
  </section>

  <!-- Printing Layouts & Template Presets -->
  <section class="rounded-xl border border-border bg-white p-5 shadow-xs">
    <div class="mb-4">
      <h3 class="text-sm font-semibold text-black">Printing Layout Structures</h3>
      <p class="text-xs text-muted-foreground">Preset and custom layouts used for one-click printing and barcode labels</p>
    </div>

    <div class="grid gap-3 sm:grid-cols-3">
      {#each layouts as layout (layout.id)}
        <div class="rounded-lg border border-border p-3.5 hover:border-black/50 transition-colors">
          <div class="flex items-center justify-between mb-1.5">
            <span class="text-xs font-semibold text-black">{layout.name}</span>
            <span class="rounded bg-muted px-1.5 py-0.5 text-[10px] font-mono capitalize text-muted-foreground">
              {layout.type}
            </span>
          </div>
          <div class="text-[11px] text-muted-foreground">
            Size: <span class="font-medium text-black">{layout.widthMm} × {layout.heightMm || 'Continuous'} mm</span>
          </div>
          <div class="text-[11px] text-muted-foreground mt-0.5">
            Elements: <span class="font-medium text-black">{layout.elements?.length || 0} draggable items</span>
          </div>
        </div>
      {/each}
    </div>
  </section>
</div>
