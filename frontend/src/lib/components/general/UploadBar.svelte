<script lang="ts">
 import { Progress } from '$lib/components/ui/progress';
 import type { Uploads } from '$lib/uploads.svelte';
 import { bytes } from '$lib/types';
 // The files on their way up: how much has gone, how fast, and about how long is left.
 let {uploads}:{uploads:Uploads}=$props();
 let left=$derived.by(()=>{const u=uploads.now;if(!u?.loaded)return '';const s=(performance.now()-u.startedAt)/1000;if(s<2)return '';const rate=u.loaded/s,wait=Math.round((u.total-u.loaded)/rate);return ` · ${bytes(Math.round(rate))}/s${wait>1?` · ${wait<60?`${wait} s`:`${Math.ceil(wait/60)} min`} left`:''}`});
</script>

{#if uploads.now}{const u=$derived(uploads.now)}{const p=$derived(Math.min(99,Math.floor(u.loaded*100/u.total)))}
<div class="grid gap-1.5 rounded-lg border bg-muted/30 p-3" role="status">
 <div class="flex flex-wrap items-center justify-between gap-x-3 gap-y-0.5 text-sm"><span class="min-w-0 truncate font-medium">Uploading <span translate="no">{u.name}</span></span><span class="tabular-nums text-muted-foreground">{bytes(u.loaded)} / {bytes(u.total)}{left} · {p}%</span></div>
 <Progress value={p}/>
</div>{/if}
