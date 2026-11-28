<script lang="ts">
 import { Toaster } from '$lib/components/ui/sonner';
 import { route } from '$lib/router.svelte';
 import Account from './Account.svelte';
 import Track from './Track.svelte';
 import Care from './Care.svelte';
 import Pay from './Pay.svelte';
 // Pages people outside the company open, with no team session: /c/<token> a customer link, /t/<code> an order's tracking page,
 // /help customer care and /help/<code> one report, /pay/<token> a payment link. Shops are their own websites on AnnexOne Cloud
 // since v1.33; an old shopping link's address (/s/, /w/) says so.
 let parts=$derived(route.path.split('/').filter(Boolean));
</script>

<Toaster position="bottom-center" closeButton/>
{#if parts[0]==='pay'&&parts[1]}{#key parts[1]}<Pay token={parts[1]}/>{/key}
{:else if parts[0]==='c'&&parts[1]}{#key parts[1]}<Account token={parts[1]}/>{/key}
{:else if parts[0]==='t'&&parts[1]}{#key parts[1]}<Track code={parts[1]}/>{/key}
{:else if parts[0]==='help'}{#key parts[1]}<Care code={parts[1]}/>{/key}
{:else if parts[0]==='s'||parts[0]==='w'}<div class="grid min-h-dvh place-items-center p-6 text-center"><div class="grid max-w-sm gap-2"><p class="text-lg font-semibold">This shop has moved</p><p class="text-muted-foreground">Shops on AnnexOne now have websites of their own. Ask the business for its new address; your orders and their tracking pages still open as before.</p></div></div>
{:else}<div class="grid min-h-dvh place-items-center p-6 text-center"><p>This page does not exist.</p></div>{/if}
