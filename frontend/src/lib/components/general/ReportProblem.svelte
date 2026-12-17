<script lang="ts">
 import { Send } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { Textarea } from '$lib/components/ui/textarea';
 import * as Dialog from '$lib/components/ui/dialog';
 import { appVersion } from '$lib/api';
 import { problemTopics } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Report a problem (Customer care, and the page of a suspended account): it goes to AnnexOne's root console, and the answer comes
 // back under Customer care → Problems, by notification and email. The app's version goes with it, so AnnexOne knows which one it was.
 let {store,open=$bindable(false),sent}:{store:WorkspaceStore;open?:boolean;sent?:()=>void}=$props();
 let topic=$state('bug');let text=$state('');let page=$state('');let busy=$state(false);
 async function send(e:SubmitEvent){e.preventDefault();busy=true;try{toast.success((await store.reportProblem({topic,text:text.trim(),page:page.trim(),version:appVersion})).message);text='';page='';open=false;sent?.()}catch(err){toast.error((err as Error).message)}finally{busy=false}}
</script>

<Dialog.Root bind:open><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg">
 <Dialog.Header><Dialog.Title>Report a problem to AnnexOne</Dialog.Title><Dialog.Description>Tell AnnexOne what went wrong. The answer shows under Customer care → Problems, and comes to {store.user?.email||'your email'}.</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={send}>
  <label class="field"><span class="label">What is it about?</span><NativeSelect class="w-full" bind:value={topic} required>{#each Object.entries(problemTopics) as [value,label] (value)}<option {value}>{label}</option>{/each}</NativeSelect></label>
  <label class="field"><span class="label">Where did it happen? (optional)</span><Input bind:value={page} maxlength={200} placeholder="Invoices, printing a bill, Settings…"/></label>
  <label class="field"><span class="label">What happened, and what did you expect?</span><Textarea bind:value={text} rows={6} required minlength={10} maxlength={3000} placeholder="Steps to see it again help most"/></label>
  <p class="label">Sent with your name, company, this device ({navigator.userAgent.includes('Mobile')?'phone':'computer'}) and AnnexOne {appVersion}. Never type a password here.</p>
  <div class="flex justify-end gap-2"><Button type="button" variant="outline" onclick={()=>open=false}>Cancel</Button><Button type="submit" disabled={busy||text.trim().length<10}><Send data-icon="inline-start"/>{busy?'Sending…':'Send report'}</Button></div>
 </form>
</Dialog.Content></Dialog.Root>
