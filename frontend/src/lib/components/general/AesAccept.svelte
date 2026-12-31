<script lang="ts">
 import { untrack } from 'svelte';
 import { BadgeCheck, PenLine, Undo2, Check, X, MousePointerClick } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import * as Dialog from '$lib/components/ui/dialog';
 import SignaturePad from './SignaturePad.svelte';
 import { dateLabel, money, imageSrc, settingsOf, type AesAcceptance } from '$lib/types';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 // Accepting what arrived on AES (backend aes_pages.rs), on either side's page. The business it reached (buyer) accepts it with a click
 // or, when its Settings → Annex Ecosystem says so, with a signature: the person's saved one, or one drawn on the pad there and then (and
 // kept as theirs when ticked). Once accepted, the sender cannot change it, and taking the acceptance back takes both businesses: one asks,
 // the other approves or declines; the one that asked may call it off.
 // rev and total are the shown bill's version and amount: what is accepted is what the person saw (seen), so a bill the sender
 // changes while it is open asks for another look first, and the API refuses one changed since.
 let {store,id,code,accept,buyer,other,writable,rev='',total=0}:{store:WorkspaceStore;id:string;code:string;accept?:AesAcceptance;buyer:boolean;other:string;writable:boolean;rev?:string;total?:number}=$props();
 // Every reload brings the bill as a new object, so what seen starts again for is read as plain text first: another bill, or an
 // acceptance given or taken back. A new version of the same bill is not among them.
 let shown=$derived(id);let given=$derived(accept?.at??'');
 let seen=$derived.by(()=>{void shown;void given;return untrack(()=>rev)});
 let changed=$derived(buyer&&!accept&&seen!==rev);
 let busy=$state(false);let signing=$state(false);let drawing=$state(false);let keep=$state(true);
 let withSign=$derived(settingsOf(store.company).aesAccept==='sign');
 let saved=$derived(store.user?.signature??'');
 let mine=$derived(accept?.undoBy===store.company.id);
 async function run(call:()=>Promise<{message?:string}>){busy=true;try{toast.success((await call()).message??'Done');signing=false;drawing=false}catch(e){toast.error((e as Error).message)}finally{busy=false}}
 const click=()=>withSign?signing=true:run(()=>store.acceptAes(id,seen));
 async function drawn(file:File){const image=await store.addImage(file,'signatures');if(keep)await store.saveSignature(image).catch(()=>{});await run(()=>store.acceptAes(id,seen,image))}
</script>

<section class="no-print grid gap-2 rounded-md border p-3" aria-label="Acceptance on AES">
 {#if accept}
  <div class="flex flex-wrap items-start gap-3">
   <BadgeCheck class="mt-0.5 size-5 shrink-0 text-emerald-700"/>
   <div class="min-w-0 flex-1"><p class="font-medium">Accepted{buyer?'':` by ${other}`} · {accept.byName}</p><p class="label">{dateLabel(accept.at.slice(0,10))} · {accept.sign?'signed':'with a click'}{buyer?'':'. You cannot change or delete it while it is accepted.'}</p></div>
   {#if accept.sign}<img src={imageSrc(accept.sign)} alt={`Signature of ${accept.byName}`} class="h-14 max-w-40 rounded border bg-white object-contain p-1"/>{/if}
  </div>
  {#if writable}
   {#if !accept.undoBy}<Button size="sm" variant="outline" class="justify-self-start" disabled={busy} onclick={()=>run(()=>store.unacceptAes(id))}><Undo2 data-icon="inline-start"/>Ask to take the acceptance back</Button>
   {:else if mine}<div class="flex flex-wrap items-center gap-2 rounded-md bg-muted px-3 py-2 text-sm"><span>You asked to take it back: waiting for {other} to approve.</span><Button size="sm" variant="ghost" disabled={busy} onclick={()=>run(()=>store.keepAccepted(id))}>Call it off</Button></div>
   {:else}<div class="flex flex-wrap items-center gap-2 rounded-md border border-amber-600/60 bg-amber-50 px-3 py-2 text-sm text-amber-900"><span>{accept.undoByName||other} asks to take the acceptance back.</span><Button size="sm" disabled={busy} onclick={()=>run(()=>store.unacceptAes(id))}><Check data-icon="inline-start"/>Approve</Button><Button size="sm" variant="outline" disabled={busy} onclick={()=>run(()=>store.keepAccepted(id))}><X data-icon="inline-start"/>Keep it accepted</Button></div>{/if}
  {/if}
 {:else if changed}
  <div class="flex flex-wrap items-center gap-3"><p class="min-w-0 flex-1 text-sm text-amber-800" role="alert">{other} changed {code} while you had it open. Look at its figures again before you accept it.</p><Button size="sm" variant="outline" onclick={()=>{seen=rev;signing=false}}>I have seen the change</Button></div>
 {:else if buyer}
  <div class="flex flex-wrap items-center gap-3"><p class="min-w-0 flex-1 text-sm">Not accepted yet. Accepting tells {other} you agree with {code}; it stays until both of you agree to take it back.</p>
   {#if writable}<Button size="sm" disabled={busy} onclick={click}>{#if withSign}<PenLine data-icon="inline-start"/>Accept with signature{:else}<MousePointerClick data-icon="inline-start"/>Accept{/if}</Button>{/if}</div>
 {:else}<p class="label">{other} has not accepted it yet.</p>{/if}
</section>

<Dialog.Root bind:open={()=>signing&&!changed,v=>signing=v}><Dialog.Content class="sm:max-w-md">
 <Dialog.Header><Dialog.Title>Sign to accept {code}</Dialog.Title><Dialog.Description>You accept {code} for {money(total)}. Your business accepts invoices with a signature. It is kept with {code}, and {other} sees it.</Dialog.Description></Dialog.Header>
 {#if saved&&!drawing}
  <div class="grid gap-3"><img src={imageSrc(saved)} alt="Your saved signature" class="h-24 justify-self-center rounded border bg-white object-contain p-2"/>
   <div class="flex flex-wrap gap-2"><Button disabled={busy} onclick={()=>run(()=>store.acceptAes(id,seen,saved))}><Check data-icon="inline-start"/>Sign with my signature</Button><Button variant="outline" onclick={()=>drawing=true}><PenLine data-icon="inline-start"/>Draw a new one</Button></div></div>
 {:else}
  <div class="grid gap-2"><SignaturePad save={drawn} cancel={()=>{if(saved)drawing=false;else signing=false}}/>
   <label class="flex items-center gap-2 text-sm"><Checkbox bind:checked={keep}/>Keep it as my signature for next time</label></div>
 {/if}
</Dialog.Content></Dialog.Root>
