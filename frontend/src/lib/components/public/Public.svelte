<script lang="ts">
 import { Toaster } from '$lib/components/ui/sonner';
 import { route } from '$lib/router.svelte';
 import Care from './Care.svelte';
 import Catalog from './Catalog.svelte';
 import SharePage from './SharePage.svelte';
 // Pages people outside the company open, with no team session: /help customer care and /help/<code> one report,
 // /share/<token> a shared storage file or folder, /catalog/<token> a brochure of the PDF Maker.
 let parts=$derived(route.path.split('/').filter(Boolean));
</script>

<Toaster position="bottom-center" closeButton/>
{#if parts[0]==='share'&&parts[1]}{#key parts[1]}<SharePage token={parts[1]}/>{/key}
{:else if parts[0]==='catalog'&&parts[1]}{#key parts[1]}<Catalog token={parts[1]}/>{/key}
{:else if parts[0]==='help'}{#key parts[1]}<Care code={parts[1]}/>{/key}
{:else}<div class="grid min-h-dvh place-items-center p-6 text-center"><p>This page does not exist.</p></div>{/if}
