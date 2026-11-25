<script lang="ts">
 import { Mail, MessageCircle, Send } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { Textarea } from '$lib/components/ui/textarea';
 import * as Dialog from '$lib/components/ui/dialog';
 import { kindLabels, type ERPRecord } from '$lib/types';
 import { stories, loadStories, profileOf } from '$lib/posts.svelte';
 import { sendDocument } from '$lib/chat.svelte';
 import { go } from '$lib/router.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Send a document's PDF (backend sendfile.go): by email to the party (or any addresses, up to five), or, when the party is a business on
 // AnnexMart (its AnnexOne profile: the business an invoice reached on AES, or the customer's linked account), in Messages. The PDF is the
 // one the app prints, drawn now with the print settings.
 let {store,record,open=$bindable(false)}:{store:WorkspaceStore;record:ERPRecord;open?:boolean}=$props();
 let party=$derived(store.records.find(x=>x.id===record.customerId));
 let to=$state('');let note=$state('');let busy=$state('');
 $effect(()=>{if(open){to=party?.email||'';note='';if(!stories.loaded)void loadStories()}});
 let business=$derived(record.aesTo||(record.customerId?profileOf(record.customerId):'')||'');
 let what=$derived(`${kindLabels[record.kind].one} ${record.code}`);
 async function pdf(){const {buildRecordPDF}=await import('$lib/pdf');const r=await buildRecordPDF(record,store.company,store.records,store.metal);return {blob:r.document.output('blob') as Blob,name:r.filename}}
 async function email(e:SubmitEvent){e.preventDefault();busy='mail';try{const {blob,name}=await pdf();toast.success((await store.emailRecord(record,to,note,blob,name)).message??'Emailed');open=false}catch(err){toast.error((err as Error).message)}finally{busy=''}}
 async function chat(){if(!business)return;busy='chat';try{const {blob,name}=await pdf();await sendDocument(business,blob,name,note.trim());toast.success(`${what} sent in Messages`);open=false;go(`/chat/${business}`)}catch(err){toast.error((err as Error).message)}finally{busy=''}}
</script>

<Dialog.Root bind:open><Dialog.Content class="sm:max-w-md">
 <Dialog.Header><Dialog.Title>Send {what}</Dialog.Title><Dialog.Description>Its PDF, as it prints, by email{business?' or in Messages':''}.</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={email}>
  <label class="field"><span class="label">Email to (up to 5, comma between)</span><Input type="text" inputmode="email" autocomplete="off" maxlength={600} required placeholder="customer@example.com" bind:value={to}/></label>
  <label class="field"><span class="label">Message (optional)</span><Textarea rows={3} maxlength={2000} bind:value={note} placeholder="Thank you for your business."/></label>
  <Dialog.Footer class="flex-wrap gap-2">
   {#if business}<Button type="button" variant="outline" disabled={!!busy} onclick={chat}><MessageCircle data-icon="inline-start"/>{busy==='chat'?'Sending…':`Send in Messages${party?` to ${party.name}`:''}`}</Button>{/if}
   <Button type="submit" disabled={!!busy||!to.trim()}>{#if busy==='mail'}<Send data-icon="inline-start"/>Sending…{:else}<Mail data-icon="inline-start"/>Email PDF{/if}</Button>
  </Dialog.Footer>
 </form>
</Dialog.Content></Dialog.Root>
