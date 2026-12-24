<script lang="ts">
  import { onDestroy } from 'svelte';
  import { Inflate } from 'pako';
  // @ts-ignore - socket.io-client v2 has no bundled types
  import io from 'socket.io-client';

  interface RateItem {
    SymbolId: string;
    Symbol: string;
    Source: string;
    Bid: string;
    Ask: string;
    High: string;
    Low: string;
    Time?: string;
    IsDisplay?: string;
  }

  interface RefItem {
    Referance_Id: number;
    Source: string;
    Symbol_Name: string;
    IsDisplay: boolean;
  }

  interface LiveSpotItem {
    symbol: string;
    Name: string;
    Bid: string;
    Ask: string;
    High: string;
    Low: string;
    LTP?: string;
    Time?: string;
  }

  interface BullionConfig {
    id: string;
    name: string;
    url: string;
    domain: string;
    socketPath: string;
    projectName: string;
    clientEvent: string;
  }

  const BULLIONS: BullionConfig[] = [
    {
      id: 'adinath',
      name: 'Adinath Jewellers',
      url: 'https://www.adinathtrading.co.in/',
      domain: 'adinathtrading.co.in',
      socketPath: '/socket.io',
      projectName: 'adinathjewellers',
      clientEvent: 'Client',
    },
    {
      id: 'pritam',
      name: 'Pritam Bullion Pvt Ltd',
      url: 'https://pritamspot.com/',
      domain: 'pritamspot.com',
      socketPath: '/pritam/socket.io',
      projectName: 'pritam',
      clientEvent: 'client',
    },
  ];

  let { bullionId, compact = false }: { bullionId?: string; compact?: boolean } = $props();
  let selectedId = $state<string>('adinath');
  let activeId = $derived(bullionId || selectedId);
  let selected = $derived(BULLIONS.find((b) => b.id === activeId) ?? BULLIONS[0]);

  let status = $state<'connecting' | 'live' | 'disconnected' | 'error'>('connecting');
  let rates = $state<RateItem[]>([]);
  let spotRates = $state<(LiveSpotItem & { displayName: string })[]>([]);
  let refMap = $state<Record<string, RefItem>>({});
  let lastUpdated = $state<string>('');
  let errorMsg = $state<string>('');
  let socket: ReturnType<typeof io> | null = null;

  const textDecoder = new TextDecoder();

  // The feeds are other companies' servers. A reply past what a rate list can be is let go, so a broken or hostile feed cannot
  // fill the memory of the visitor's browser: 256 KB as sent, 4 MB opened up, 200 rows shown.
  const MAX_FRAME = 256 * 1024;
  const MAX_OPENED = 4 * 1024 * 1024;
  const MAX_ROWS = 200;
  function opened(bytes: Uint8Array): Uint8Array {
    if (bytes.length > MAX_FRAME) throw new Error('The feed sent too much');
    const stream = new Inflate();
    const parts: Uint8Array[] = [];
    let size = 0;
    stream.onData = (chunk: Uint8Array) => {
      size += chunk.length;
      if (size > MAX_OPENED) throw new Error('The feed sent too much');
      parts.push(chunk);
    };
    stream.push(bytes, true);
    if (stream.err) throw new Error(stream.msg || 'The feed sent something unreadable');
    const out = new Uint8Array(size);
    let at = 0;
    for (const p of parts) {
      out.set(p, at);
      at += p.length;
    }
    return out;
  }

  async function decodeZlib<T>(raw: unknown): Promise<T | null> {
    try {
      if (raw instanceof Blob) {
        if (raw.size > MAX_FRAME) return null;
        const buf = await raw.arrayBuffer();
        return JSON.parse(textDecoder.decode(opened(new Uint8Array(buf)))) as T;
      }
      if (raw instanceof ArrayBuffer || ArrayBuffer.isView(raw)) {
        const bytes = raw instanceof ArrayBuffer ? new Uint8Array(raw) : new Uint8Array(raw.buffer, raw.byteOffset, raw.byteLength);
        return JSON.parse(textDecoder.decode(opened(bytes))) as T;
      }
      if (typeof raw === 'string') return raw.length > MAX_OPENED ? null : (JSON.parse(raw) as T);
      return raw as T;
    } catch {
      return null;
    }
  }

  function applyRefList(list: RefItem[] | null) {
    if (!Array.isArray(list)) return;
    const map: Record<string, RefItem> = {};
    for (const item of list.slice(0, MAX_ROWS)) {
      map[item.Source] = item;
    }
    refMap = map;
  }

  function applySpotList(list: LiveSpotItem[] | null) {
    if (!Array.isArray(list)) return;
    spotRates = list
      .slice(0, MAX_ROWS)
      .filter((item) => {
        const ref = refMap[item.symbol];
        return ref ? ref.IsDisplay : true;
      })
      .map((item) => ({
        ...item,
        displayName: refMap[item.symbol]?.Symbol_Name || item.symbol,
      }));
    lastUpdated = new Date().toLocaleTimeString();
  }

  let connectionSeq = 0;

  function closeSocket() {
    if (socket) {
      socket.removeAllListeners();
      socket.disconnect();
      socket.close();
      socket = null;
    }
  }

  function connectTo(bullion: BullionConfig) {
    closeSocket();
    const seq = ++connectionSeq;

    status = 'connecting';
    rates = [];
    spotRates = [];
    refMap = {};
    lastUpdated = '';
    errorMsg = '';

    const s = io({
      path: bullion.socketPath,
      forceNew: true,
      transports: ['polling', 'websocket'],
      reconnection: true,
      reconnectionDelay: 2000,
    });
    socket = s;

    s.on('connect', () => {
      if (seq !== connectionSeq) return;
      status = 'live';
      errorMsg = '';
      s.emit(bullion.clientEvent, bullion.projectName);
      s.emit('room', bullion.projectName);
    });

    s.on('ClientData', async (raw: string | RefItem[]) => {
      const decoded = await decodeZlib<RefItem[]>(raw);
      if (seq !== connectionSeq) return;
      applyRefList(decoded);
    });

    s.on('refDetails', async (raw: unknown) => {
      const decoded = await decodeZlib<RefItem[]>(raw);
      if (seq !== connectionSeq) return;
      applyRefList(decoded);
    });

    s.on('message', (data: { Rate?: RateItem[] }) => {
      if (seq !== connectionSeq) return;
      if (data && Array.isArray(data.Rate)) {
        rates = data.Rate.slice(0, MAX_ROWS).filter((r) => r.IsDisplay !== 'False');
        lastUpdated = new Date().toLocaleTimeString();
      }
    });

    s.on('mainProduct', async (raw: unknown) => {
      const decoded = await decodeZlib<Record<string, unknown>[] | { Rate?: RateItem[] }>(raw);
      if (seq !== connectionSeq) return;
      const list = (Array.isArray(decoded) ? decoded : decoded?.Rate) as Record<string, unknown>[] | undefined;
      if (Array.isArray(list)) {
        rates = list
          .slice(0, MAX_ROWS)
          .filter((r: Record<string, unknown>) => r.isView !== false && r.IsDisplay !== 'False')
          .map((r: Record<string, unknown>) => ({
            SymbolId: String(r.SymbolId ?? r.id ?? ''),
            Symbol: String(r.Symbol ?? r.name ?? ''),
            Source: String(r.Source ?? r.src ?? ''),
            Bid: String(r.Bid ?? r.bid ?? '--'),
            Ask: String(r.Ask ?? r.ask ?? '--'),
            High: String(r.High ?? r.high ?? '--'),
            Low: String(r.Low ?? r.low ?? '--'),
            Time: String(r.Time ?? r.time ?? ''),
          }));
        lastUpdated = new Date().toLocaleTimeString();
      }
    });

    s.on('Liverate', (data: LiveSpotItem[]) => {
      if (seq !== connectionSeq) return;
      applySpotList(data);
    });

    s.on('refProduct', async (raw: unknown) => {
      const decoded = await decodeZlib<LiveSpotItem[]>(raw);
      if (seq !== connectionSeq) return;
      applySpotList(decoded);
    });

    s.on('connect_error', (err: Error) => {
      if (seq !== connectionSeq) return;
      status = 'error';
      errorMsg = err?.message || 'Connection error';
    });

    s.on('disconnect', () => {
      if (seq !== connectionSeq) return;
      status = 'disconnected';
    });
  }

  $effect(() => {
    connectTo(selected);
    return () => {
      connectionSeq++;
      closeSocket();
    };
  });

  onDestroy(() => {
    connectionSeq++;
    closeSocket();
  });
</script>

<section class={compact ? 'grid gap-4' : 'grid gap-8'}>
  {#if compact}
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div class="flex flex-wrap items-center gap-2 text-sm">
        <span
          class="inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-xs font-medium {status === 'live'
            ? 'bg-emerald-50 text-emerald-700 ring-1 ring-emerald-600/20'
            : status === 'connecting'
              ? 'bg-amber-50 text-amber-700 ring-1 ring-amber-600/20'
              : 'bg-red-50 text-red-700 ring-1 ring-red-600/20'}"
        >
          <span
            class="size-1.5 rounded-full {status === 'live'
              ? 'animate-pulse bg-emerald-600'
              : status === 'connecting'
                ? 'bg-amber-500'
                : 'bg-red-600'}"
          ></span>
          {status === 'live' ? 'Live' : status === 'connecting' ? 'Connecting…' : status === 'error' ? 'Error' : 'Disconnected'}
        </span>
        <span class="text-muted-foreground">
          <strong class="font-medium text-foreground">{selected.name}</strong>
          (<a class="underline hover:text-foreground" href={selected.url} target="_blank" rel="noopener noreferrer">{selected.domain}</a>)
        </span>
      </div>
      {#if lastUpdated}
        <span class="font-mono text-xs text-muted-foreground">Last tick: <strong class="text-foreground">{lastUpdated}</strong></span>
      {/if}
    </div>
  {:else}
    <div class="flex flex-wrap items-start justify-between gap-4 border-b pb-5">
      <div class="grid gap-2">
        <div class="flex flex-wrap items-center gap-2.5">
          <h1 class="text-2xl font-semibold tracking-tight sm:text-3xl">Live Bullion Rates</h1>
          <span
            class="inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-xs font-medium {status === 'live'
              ? 'bg-emerald-50 text-emerald-700 ring-1 ring-emerald-600/20'
              : status === 'connecting'
                ? 'bg-amber-50 text-amber-700 ring-1 ring-amber-600/20'
                : 'bg-red-50 text-red-700 ring-1 ring-red-600/20'}"
          >
            <span
              class="size-1.5 rounded-full {status === 'live'
                ? 'animate-pulse bg-emerald-600'
                : status === 'connecting'
                  ? 'bg-amber-500'
                  : 'bg-red-600'}"
            ></span>
            {status === 'live' ? 'Live' : status === 'connecting' ? 'Connecting…' : status === 'error' ? 'Error' : 'Disconnected'}
          </span>
        </div>
        <p class="text-sm text-muted-foreground">
          Bullion: <strong class="font-medium text-foreground">{selected.name}</strong>
          (<a class="underline hover:text-foreground" href={selected.url} target="_blank" rel="noopener noreferrer">{selected.domain}</a>)
        </p>
      </div>

      <div class="flex flex-wrap items-center gap-4">
        <label class="grid gap-1 text-xs text-muted-foreground">
          <span>Select Bullion</span>
          <select
            bind:value={selectedId}
            class="rounded-lg border bg-background px-3 py-1.5 text-sm font-medium text-foreground shadow-sm focus:outline-none focus:ring-2 focus:ring-ring"
          >
            {#each BULLIONS as b (b.id)}
              <option value={b.id}>{b.name}</option>
            {/each}
          </select>
        </label>

        {#if lastUpdated}
          <div class="text-right text-xs text-muted-foreground">
            <div>Last tick</div>
            <div class="font-mono text-sm font-medium text-foreground">{lastUpdated}</div>
          </div>
        {/if}
      </div>
    </div>
  {/if}

  {#if errorMsg}
    <div class="rounded-lg border border-red-200 bg-red-50 px-4 py-3 text-sm text-red-700">
      Unable to connect to live feed: {errorMsg}
    </div>
  {/if}

  {#if rates.length === 0 && spotRates.length === 0}
    <div class="rounded-xl border bg-card p-8 text-center text-sm text-muted-foreground">
      {status === 'live' ? 'Waiting for first rate tick…' : `Connecting to ${selected.name} live rate stream…`}
    </div>
  {:else}
    {#if rates.length > 0}
      <div class="grid gap-3">
        <h2 class="text-sm font-semibold uppercase tracking-wider text-muted-foreground">Bullion Products</h2>
        <div class="overflow-x-auto rounded-xl border bg-card shadow-sm">
          <table class="w-full text-left text-sm">
            <thead class="border-b bg-muted/50 text-xs uppercase tracking-wider text-muted-foreground">
              <tr>
                <th class="px-4 py-3 font-medium">Symbol</th>
                <th class="px-4 py-3 font-medium">Source</th>
                <th class="px-4 py-3 text-right font-medium">Bid</th>
                <th class="px-4 py-3 text-right font-medium">Ask</th>
                <th class="px-4 py-3 text-right font-medium">High</th>
                <th class="px-4 py-3 text-right font-medium">Low</th>
                <th class="px-4 py-3 text-right font-medium">Time</th>
              </tr>
            </thead>
            <tbody class="divide-y">
              {#each rates as item (item.SymbolId)}
                <tr class="hover:bg-muted/30">
                  <td class="px-4 py-3.5 font-medium text-foreground">{item.Symbol}</td>
                  <td class="px-4 py-3.5 text-muted-foreground">{item.Source}</td>
                  <td class="px-4 py-3.5 text-right font-mono font-semibold tabular-nums text-emerald-700">{item.Bid}</td>
                  <td class="px-4 py-3.5 text-right font-mono font-semibold tabular-nums text-blue-700">{item.Ask}</td>
                  <td class="px-4 py-3.5 text-right font-mono tabular-nums text-muted-foreground">{item.High}</td>
                  <td class="px-4 py-3.5 text-right font-mono tabular-nums text-muted-foreground">{item.Low}</td>
                  <td class="px-4 py-3.5 text-right font-mono text-xs text-muted-foreground">{item.Time ?? '—'}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      </div>
    {/if}

    {#if spotRates.length > 0}
      <div class="grid gap-3">
        <h2 class="text-sm font-semibold uppercase tracking-wider text-muted-foreground">COMEX, Futures &amp; INR Spot</h2>
        <div class="overflow-x-auto rounded-xl border bg-card shadow-sm">
          <table class="w-full text-left text-sm">
            <thead class="border-b bg-muted/50 text-xs uppercase tracking-wider text-muted-foreground">
              <tr>
                <th class="px-4 py-3 font-medium">Symbol</th>
                <th class="px-4 py-3 text-right font-medium">Bid</th>
                <th class="px-4 py-3 text-right font-medium">Ask</th>
                <th class="px-4 py-3 text-right font-medium">High</th>
                <th class="px-4 py-3 text-right font-medium">Low</th>
                <th class="px-4 py-3 text-right font-medium">Time</th>
              </tr>
            </thead>
            <tbody class="divide-y">
              {#each spotRates as item (item.symbol)}
                <tr class="hover:bg-muted/30">
                  <td class="px-4 py-3.5 font-medium text-foreground">{item.displayName}</td>
                  <td class="px-4 py-3.5 text-right font-mono font-semibold tabular-nums text-emerald-700">{item.Bid}</td>
                  <td class="px-4 py-3.5 text-right font-mono font-semibold tabular-nums text-blue-700">{item.Ask}</td>
                  <td class="px-4 py-3.5 text-right font-mono tabular-nums text-muted-foreground">{item.High}</td>
                  <td class="px-4 py-3.5 text-right font-mono tabular-nums text-muted-foreground">{item.Low}</td>
                  <td class="px-4 py-3.5 text-right font-mono text-xs text-muted-foreground">{item.Time ?? '—'}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      </div>
    {/if}
  {/if}
</section>
