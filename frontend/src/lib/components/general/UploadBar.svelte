<script lang="ts">
 import { Globe, Lock, X } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Progress } from '$lib/components/ui/progress';
 import * as Tabs from '$lib/components/ui/tabs';
 import { api, type Reply } from '$lib/api';
 import type { Uploads } from '$lib/uploads.svelte';
 import { bytes } from '$lib/types';
 // The files on their way up: how much has gone, how fast, and about how long is left; then the pictures of the CAD files being drawn.
 // Once they are up the owner (canManage) can still say whether they are private or public.
 let {uploads,canManage=false,onchanged=()=>{}}:{uploads:Uploads;canManage?:boolean;onchanged?:()=>void}=$props();
 let left=$derived.by(()=>{const u=uploads.now;if(!u?.loaded)return '';const s=(performance.now()-u.startedAt)/1000;if(s<2)return '';const rate=u.loaded/s,wait=Math.round((u.total-u.loaded)/rate);return ` · ${bytes(Math.round(rate))}/s${wait>1?` · ${wait<60?`${wait} s`:`${Math.ceil(wait/60)} min`} left`:''}`});
 let busy=$state(false);
 async function setHidden(hide:boolean){const d=uploads.done;if(!d||d.hide===hide||busy)return;busy=true;
  // The API takes 200 items a request.
  try{for(let i=0;i<d.ids.length;i+=200)await api<Reply>('/storage/access','PUT',{ids:d.ids.slice(i,i+200),private:hide});uploads.done={...d,hide};toast.success(hide?'Private now: only you and the people you name see them':'Public now: the people you gave the folder to see them');onchanged()}
  catch(e){toast.error((e as Error).message)}finally{busy=false}}
</script>

{#if uploads.now}{const u=$derived(uploads.now)}{const p=$derived(Math.min(99,Math.floor(u.loaded*100/u.total)))}
<div class="grid gap-1.5 rounded-2xl border bg-muted/30 p-3" role="status">
 <div class="flex flex-wrap items-center justify-between gap-x-3 gap-y-0.5 text-sm"><span class="min-w-0 truncate font-medium">Uploading <span translate="no">{u.name}</span></span><span class="tabular-nums text-muted-foreground">{bytes(u.loaded)} / {bytes(u.total)}{left} · {p}%</span></div>
 <Progress value={p}/>
</div>{/if}
{#if uploads.drawing}{const d=$derived(uploads.drawing)}<div class="grid gap-1.5 rounded-2xl border bg-muted/30 p-3" role="status">
 <div class="flex items-center justify-between gap-3 text-sm"><span class="font-medium">Drawing the pictures of the CAD files</span><span class="text-muted-foreground tabular-nums">{d.done} / {d.total}</span></div>
 <Progress value={d.done*100/d.total}/>
</div>{/if}
{#if uploads.done&&!uploads.now}{const d=$derived(uploads.done)}<div class="flex flex-wrap items-center gap-x-3 gap-y-2 rounded-2xl border bg-white p-3 text-sm">
 <span class="flex min-w-0 flex-1 basis-48 items-center gap-2 font-medium">{#if d.hide||d.closed}<Lock class="size-4 shrink-0"/>{:else}<Globe class="size-4 shrink-0"/>{/if}{d.count} {d.count===1?'file':'files'} uploaded</span>
 {#if d.closed}<span class="label">Private, as the folder is</span>
 {:else if canManage&&d.ids.length}<Tabs.Root value={d.hide?'private':'public'} onValueChange={v=>void setHidden(v==='private')}><Tabs.List aria-label="Who sees them"><Tabs.Trigger value="private" disabled={busy}><Lock/>Private</Tabs.Trigger><Tabs.Trigger value="public" disabled={busy}><Globe/>Public</Tabs.Trigger></Tabs.List></Tabs.Root>
 {:else}<span class="label">{d.hide?'Private':'Public'}</span>{/if}
 <Button size="icon-sm" variant="ghost" aria-label="Close" onclick={()=>uploads.done=null}><X/></Button>
</div>{/if}
