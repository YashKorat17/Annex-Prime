<script lang="ts">
 import { Toaster } from '$lib/components/ui/sonner';
 import { route } from '$lib/router.svelte';
 import { onMart, shopSlug } from '$lib/site';
 import Shop from './Shop.svelte';
 import Account from './Account.svelte';
 import Track from './Track.svelte';
 import Care from './Care.svelte';
 import MartShell from '$lib/components/mart/MartShell.svelte';
 import MartHome from '$lib/components/mart/MartHome.svelte';
 import MartProfile from '$lib/components/mart/MartProfile.svelte';
 import MartTag from '$lib/components/mart/MartTag.svelte';
 import MartExplore from '$lib/components/mart/MartExplore.svelte';
 import MartReels from '$lib/components/mart/MartReels.svelte';
 import MartPostPage from '$lib/components/mart/MartPostPage.svelte';
 import Pay from './Pay.svelte';
 // Pages people outside the company open, with no team session: /s/<token> a shopping link, /c/<token> a customer link,
 // /t/<code> an order's tracking page, /help customer care and /help/<code> one report. On a shop's own web address,
 // <slug>.<DOMAIN>, every other path is that shop's: the API takes its slug in place of the token. /m is public AnnexMart: the
 // directory, /m/<slug> a business's profile and /m/tags/<tag> a hashtag (lib/mart.ts); on AnnexMart's own address every path is
 // AnnexMart's, without the /m: / the feed, /explore, /reels, /tags/<tag>, /p/<post> and /<handle>. /pay/<token> is a payment link.
 let parts=$derived(route.path.split('/').filter(Boolean));
 let mart=$derived(onMart?parts:parts[0]==='m'?parts.slice(1):null);
 const one=(p:string)=>decodeURIComponent(p).toLowerCase();
</script>

<Toaster position="bottom-center" closeButton/>
{#if mart}<MartShell full={mart[0]==='reels'}>
 {#if !mart.length}<MartHome/>
 {:else if mart[0]==='explore'&&mart.length===1}<MartExplore/>
 {:else if mart[0]==='reels'&&mart.length===1}<MartReels/>
 {:else if mart[0]==='tags'&&mart[1]&&mart.length===2}{#key mart[1]}<MartTag tag={one(mart[1])}/>{/key}
 {:else if mart[0]==='p'&&mart[1]&&mart.length===2}{#key mart[1]}<MartPostPage id={mart[1]}/>{/key}
 {:else if mart.length===1}{#key mart[0]}<MartProfile slug={one(mart[0])}/>{/key}
 {:else}<div class="grid place-items-center py-24 text-center"><p class="text-lg font-semibold">This page isn’t available</p></div>{/if}
</MartShell>
{:else if parts[0]==='pay'&&parts[1]}{#key parts[1]}<Pay token={parts[1]}/>{/key}
{:else if parts[0]==='s'&&parts[1]}{#key parts[1]}<Shop token={parts[1]} base={`/s/${parts[1]}`}/>{/key}
{:else if parts[0]==='c'&&parts[1]}{#key parts[1]}<Account token={parts[1]}/>{/key}
{:else if parts[0]==='t'&&parts[1]}{#key parts[1]}<Track code={parts[1]}/>{/key}
{:else if parts[0]==='help'}{#key parts[1]}<Care code={parts[1]}/>{/key}
{:else if shopSlug}<Shop token={shopSlug} base=""/>
{:else}<div class="grid min-h-dvh place-items-center p-6 text-center"><p>This page does not exist.</p></div>{/if}
