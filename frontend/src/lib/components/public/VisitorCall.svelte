<script lang="ts">
 import { Phone, Video, X } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { CallSession, getMedia } from '$lib/call.svelte';
 import { patterns, title, validPhone } from '$lib/validate';
 import type { CallJoin } from '$lib/types';
 import CallScreen from '../CallScreen.svelte';
 // A customer calling a business: their name and phone (kept on this browser for next time), then the call itself. The business
 // sees who calls and can call back if nobody was free. start rings the business and returns this side's key; askable is what
 // the customer can ask to see on camera.
 type Askable={id:string;name:string;image?:string};
 let {seller,video:startVideo,about='',name:givenName='',phone:givenPhone='',askable=[],start,close}:{seller:string;video:boolean;about?:string;name?:string;phone?:string;askable?:Askable[];start:(who:{name:string;phone:string;video:boolean})=>Promise<Omit<CallJoin,'side'>>;close:()=>void}=$props();
 const savedKey='annexprime-caller';
 const saved:{name?:string;phone?:string}=(()=>{try{return JSON.parse(localStorage.getItem(savedKey)||'{}')}catch{return {}}})();
 let name=$state((()=>givenName||saved.name||'')());let phone=$state((()=>givenPhone||saved.phone||'')());let video=$state((()=>startVideo)());
 let busy=$state(false);let error=$state('');let session=$state<CallSession|null>(null);
 async function call(e?:SubmitEvent){e?.preventDefault();error='';
  if(name.trim().length<2){error='Enter your name.';return}
  if(!validPhone(phone.trim())){error='Enter a valid phone number, so we can call you back.';return}
  try{localStorage.setItem(savedKey,JSON.stringify({name:name.trim(),phone:phone.trim()}))}catch{/* no storage: asked again next time */}
  busy=true;let media:MediaStream|null=null;
  try{media=await getMedia(video);const join=await start({name:name.trim(),phone:phone.trim(),video});const s=new CallSession({...join,side:'a'},media);session=s;s.start()}
  catch(err){for(const t of media?.getTracks()??[])t.stop();error=(err as Error).message}
  finally{busy=false}}
</script>

{#if session}<CallScreen {session} peer={seller} {about} {askable} close={()=>{session=null;close()}} again={()=>{session=null;void call()}}/>
{:else}
 <div class="fixed inset-0 z-[70] grid place-items-end bg-black/50 p-0 sm:place-items-center sm:p-4" role="presentation" onclick={e=>{if(e.target===e.currentTarget&&!busy)close()}}>
  <div class="w-full sm:max-w-md" role="dialog" aria-modal="true" aria-label={`Call ${seller}`}><form class="grid w-full gap-4 rounded-t-2xl bg-white p-5 shadow-2xl sm:rounded-2xl" onsubmit={call}>
   <div class="flex items-start justify-between gap-3"><div><h2 class="text-lg font-semibold">Call {seller}</h2><p class="label">{about||'Talk to us and see our pieces live on camera.'}</p></div><button type="button" aria-label="Close" onclick={close}><X class="size-5"/></button></div>
   <div class="flex flex-wrap gap-1.5" role="radiogroup" aria-label="Kind of call"><label class="choice"><input type="radio" class="sr-only" name="kind" checked={video} onchange={()=>video=true}/>Video call</label><label class="choice"><input type="radio" class="sr-only" name="kind" checked={!video} onchange={()=>video=false}/>Voice call</label></div>
   <div class="grid gap-3 sm:grid-cols-2">
    <label class="field"><span class="label">Your name</span><Input bind:value={name} required minlength={2} maxlength={100} oninput={title} autocomplete="name"/></label>
    <label class="field"><span class="label">Phone</span><Input bind:value={phone} type="tel" required pattern={patterns.phone} autocomplete="tel"/></label>
   </div>
   <p class="label">{video?'Your browser asks to use the camera and microphone. You can turn your camera off on the call; the shop still shows you its pieces.':'Your browser asks to use the microphone.'} Your name and number go only to {seller}, so they can call you back if nobody is free.</p>
   {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
   <Button type="submit" size="lg" disabled={busy}>{#if video}<Video data-icon="inline-start"/>{:else}<Phone data-icon="inline-start"/>{/if}{busy?'Calling…':video?'Start video call':'Start voice call'}</Button>
  </form></div>
 </div>
{/if}
