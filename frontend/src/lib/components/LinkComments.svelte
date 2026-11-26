<script lang="ts">
 import { onMount } from 'svelte';
 import { BadgeCheck, Eye, EyeOff, MessageSquareReply, Star, Trash2 } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Badge } from '$lib/components/ui/badge';
 import { Textarea } from '$lib/components/ui/textarea';
 import * as Empty from '$lib/components/ui/empty';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { api, type Reply } from '$lib/api';
 import { whenLabel, type LinkComment } from '$lib/types';
 // Links → Comments (backend linkcomments.go): what buyers wrote under products on the shopping links, newest first. Reply (the
 // reply shows under the comment on every link with the product), hide one from buyers, or delete it.
 let comments=$state<LinkComment[]>([]);let loading=$state(true);let busy=$state(false);let replying=$state('');let text=$state('');let filter=$state<'all'|'open'|'hidden'>('all');
 async function load(){try{comments=(await api<Reply<LinkComment[]>>('/link-comments')).data}catch(e){toast.error((e as Error).message)}finally{loading=false}}
 onMount(load);
 async function change(m:LinkComment,body:{reply?:string;hidden?:boolean}){busy=true;try{const r=await api<Reply>(`/link-comments/${m.id}`,'PATCH',body);toast.success(r.message);replying='';await load()}catch(e){toast.error((e as Error).message)}finally{busy=false}}
 async function remove(m:LinkComment){if(!confirm(`Delete ${m.name}'s comment on ${m.productName}? This cannot be undone.`))return;busy=true;try{const r=await api<Reply>(`/link-comments/${m.id}`,'DELETE');toast.success(r.message);await load()}catch(e){toast.error((e as Error).message)}finally{busy=false}}
 let shown=$derived(comments.filter(m=>filter==='all'||(filter==='hidden'?m.hidden:!m.reply&&!m.hidden)));
</script>

<div class="grid gap-3">
 <ToggleGroup.Root type="single" variant="outline" size="sm" value={filter} onValueChange={v=>{if(v)filter=v as typeof filter}} aria-label="Show">{#each [['all',`All (${comments.length})`],['open',`Not answered (${comments.filter(m=>!m.reply&&!m.hidden).length})`],['hidden',`Hidden (${comments.filter(m=>m.hidden).length})`]] as [value,label] (value)}<ToggleGroup.Item {value} class="px-3">{label}</ToggleGroup.Item>{/each}</ToggleGroup.Root>
 {#if loading}<p class="label py-8 text-center">Loading…</p>
 {:else if !shown.length}<Empty.Root class="border"><Empty.Header><Empty.Title>No comments here</Empty.Title><Empty.Description>Buyers' comments on your shopping links' products show here. Turn comments on or off on each link.</Empty.Description></Empty.Header></Empty.Root>
 {:else}<ul class="grid gap-2">{#each shown as m (m.id)}<li class={['grid gap-2 rounded-lg border p-3',m.hidden&&'bg-muted/50']}>
  <div class="flex flex-wrap items-center gap-2"><span class="font-medium" translate="no">{m.name}</span>{#if m.verified}<BadgeCheck class="size-4" aria-label="Signed in"/>{/if}{#if m.stars}<span class="inline-flex" aria-label={`${m.stars} of 5 stars`}>{#each [1,2,3,4,5] as n (n)}<Star class={['size-3.5',n<=m.stars?'fill-current':'text-muted-foreground']}/>{/each}</span>{/if}{#if m.hidden}<Badge variant="outline">Hidden</Badge>{/if}<span class="label ml-auto text-xs">{m.productName} · {m.linkName} · {whenLabel(m.at)}</span></div>
  <p class="whitespace-pre-wrap break-words" translate="no">{m.text}</p>
  {#if m.reply&&replying!==m.id}<div class="rounded-md bg-muted px-3 py-2 text-sm"><span class="label">Your reply</span><p class="whitespace-pre-wrap" translate="no">{m.reply}</p></div>{/if}
  {#if replying===m.id}<form class="grid gap-2" onsubmit={e=>{e.preventDefault();void change(m,{reply:text})}}><Textarea bind:value={text} rows={2} maxlength={1000} placeholder="Thank you! This design also comes in…"/><div class="flex gap-2"><Button type="submit" size="sm" disabled={busy}>Save reply</Button><Button type="button" size="sm" variant="ghost" onclick={()=>replying=''}>Cancel</Button>{#if m.reply}<Button type="button" size="sm" variant="ghost" disabled={busy} onclick={()=>change(m,{reply:''})}>Remove reply</Button>{/if}</div></form>
  {:else}<div class="flex flex-wrap gap-1"><Button size="sm" variant="outline" onclick={()=>{replying=m.id;text=m.reply??''}}><MessageSquareReply data-icon="inline-start"/>{m.reply?'Edit reply':'Reply'}</Button><Button size="sm" variant="ghost" disabled={busy} onclick={()=>change(m,{hidden:!m.hidden})}>{#if m.hidden}<Eye data-icon="inline-start"/>Show{:else}<EyeOff data-icon="inline-start"/>Hide{/if}</Button><Button size="sm" variant="ghost" disabled={busy} onclick={()=>remove(m)}><Trash2 data-icon="inline-start"/>Delete</Button></div>{/if}
 </li>{/each}</ul>{/if}
</div>
