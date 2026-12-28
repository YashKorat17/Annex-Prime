<script lang="ts">
 import type { Component } from 'svelte';
 import { bootDone } from '$lib/boot';
 import { route } from '$lib/router.svelte';
 // Pages people outside the company open, with no team session: /help customer care and /help/<code> one report,
 // /share/<token> a shared storage file or folder, /catalog/<token> a link to the business's products. Each brings its own code
 // alone, so a customer's phone loads nothing of the others.
 let parts=$derived(route.path.split('/').filter(Boolean));
 type Page<P extends Record<string,unknown>>=Promise<{default:Component<P>}>;
 const care=():Page<{code?:string}>=>import('./Care.svelte'),share=():Page<{token:string}>=>import('./SharePage.svelte'),catalog=():Page<{token:string}>=>import('./Catalog.svelte');
 // A page that could not load is not kept behind the outline of the page (boot.ts); a link's page takes that away itself.
 const lift=()=>{bootDone()};
 const messages=()=>import('$lib/components/ui/sonner');
</script>

{#snippet lost()}<div {@attach lift} class="grid min-h-dvh place-items-center p-6 text-center"><p>The page could not load. Check the connection and open it again.</p></div>{/snippet}

{#if parts[0]==='catalog'&&parts[1]}{#await catalog() then page}{const C=page.default}{#key parts[1]}<C token={parts[1]}/>{/key}{:catch}{@render lost()}{/await}
{:else}
 {#await messages() then {Toaster}}<Toaster position="bottom-center" closeButton/>{/await}
 {#if parts[0]==='share'&&parts[1]}{#await share() then page}{const C=page.default}{#key parts[1]}<C token={parts[1]}/>{/key}{:catch}{@render lost()}{/await}
 {:else if parts[0]==='help'}{#await care() then page}{const C=page.default}{#key parts[1]}<C code={parts[1]}/>{/key}{:catch}{@render lost()}{/await}
 {:else}<div class="grid min-h-dvh place-items-center p-6 text-center"><p>This page does not exist.</p></div>{/if}
{/if}
