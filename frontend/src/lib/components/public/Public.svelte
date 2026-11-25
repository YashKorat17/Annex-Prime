<script lang="ts">
 import { Toaster } from '$lib/components/ui/sonner';
 import { route } from '$lib/router.svelte';
 import { shopSlug } from '$lib/site';
 import Shop from './Shop.svelte';
 import Account from './Account.svelte';
 import Track from './Track.svelte';
 import Care from './Care.svelte';
 import MartShell from '$lib/components/mart/MartShell.svelte';
 import MartHome from '$lib/components/mart/MartHome.svelte';
 import MartProfile from '$lib/components/mart/MartProfile.svelte';
 import MartTag from '$lib/components/mart/MartTag.svelte';
 // Pages people outside the company open, with no team session: /s/<token> a shopping link, /c/<token> a customer link,
 // /t/<code> an order's tracking page, /help customer care and /help/<code> one report. On a shop's own web address,
 // <slug>.<DOMAIN>, every other path is that shop's: the API takes its slug in place of the token. /m is public AnnexMart: the
 // directory, /m/<slug> a business's profile and /m/tags/<tag> a hashtag (lib/mart.ts).
 let parts=$derived(route.path.split('/').filter(Boolean));
</script>

<Toaster position="bottom-center" closeButton/>
{#if parts[0]==='m'}<MartShell>{#if parts[1]==='tags'&&parts[2]}{#key parts[2]}<MartTag tag={decodeURIComponent(parts[2]).toLowerCase()}/>{/key}{:else if parts[1]}{#key parts[1]}<MartProfile slug={parts[1].toLowerCase()}/>{/key}{:else}<MartHome/>{/if}</MartShell>
{:else if parts[0]==='s'&&parts[1]}{#key parts[1]}<Shop token={parts[1]} base={`/s/${parts[1]}`}/>{/key}
{:else if parts[0]==='c'&&parts[1]}{#key parts[1]}<Account token={parts[1]}/>{/key}
{:else if parts[0]==='t'&&parts[1]}{#key parts[1]}<Track code={parts[1]}/>{/key}
{:else if parts[0]==='help'}{#key parts[1]}<Care code={parts[1]}/>{/key}
{:else if shopSlug}<Shop token={shopSlug} base=""/>
{:else}<div class="grid min-h-dvh place-items-center p-6 text-center"><p>This page does not exist.</p></div>{/if}
