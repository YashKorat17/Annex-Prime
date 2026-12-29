<script lang="ts">
 import { Badge } from '$lib/components/ui/badge';
 import { changelog } from '$lib/changelog';
 import { appVersion } from '$lib/api';
 import { dateLabel } from '$lib/types';
 // Changelog: every version of AnnexOne and what it changed, newest first (lib/changelog.ts); the running one is marked.
</script>
<div class="mx-auto grid max-w-3xl gap-4">
 <div class="grid gap-1"><h2 class="text-2xl font-semibold tracking-tight">Changelog</h2><p class="label">Every version of AnnexOne and what it changed, newest first. You are on version {appVersion}.</p></div>
 <ol class="grid gap-3">
  {#each changelog as r (r.version)}
   <li class="grid gap-2 rounded-2xl border bg-white p-4">
    <div class="flex flex-wrap items-center gap-2"><h3 class="font-semibold">Version {r.version}</h3>{#if r.version===appVersion}<Badge>This version</Badge>{/if}<span class="label ml-auto">{dateLabel(r.date)}</span></div>
    <ul class="grid list-disc gap-1 pl-5 text-sm">{#each r.changes as c}<li>{c}</li>{/each}</ul>
    {#if r.desktop}<div class="grid gap-1 border-t pt-2"><span class="label font-medium">AnnexOne Desktop {r.desktop.version}</span><ul class="grid list-disc gap-1 pl-5 text-sm">{#each r.desktop.changes as c}<li>{c}</li>{/each}</ul></div>{/if}
   </li>
  {/each}
 </ol>
</div>
