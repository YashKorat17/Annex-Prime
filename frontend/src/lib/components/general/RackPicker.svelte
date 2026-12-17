<script lang="ts">
 import { Camera, X } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import Combobox from './Combobox.svelte';
 import { beep } from '$lib/tone';
 import { toast } from 'svelte-sonner';
 import { qtyLabel, type ERPRecord } from '$lib/types';
 // A bill line's rack: search racks by name, code, group or QR code (a barcode scanner typing the rack's code picks it at once),
 // or scan the rack's QR label with this device's camera. held: how much of the line's product each rack holds, listed first.
 let {choices,value=$bindable(''),label,onchange,class:cls=''}:{choices:{r:ERPRecord;held:number;pieces?:number}[];value?:string;label:string;onchange?:(id:string)=>void;class?:string}=$props();
 let camera=$state(false);let error=$state('');
 let options=$derived(choices.map(({r,held,pieces})=>({value:r.id,label:r.name,hint:[held||(pieces??0)?`${qtyLabel(held,pieces??0)} here`:'',r.group,r.code].filter(Boolean).join(' · '),text:[r.name,r.code,r.group,r.qrCode].join(' '),exact:[r.qrCode,r.code,r.name].filter(Boolean)})));
 function pick(id:string){value=id;error='';onchange?.(id)}
 function scanned(code:string){
  const text=code.trim();const old=/^annexprime:v1:[^:]+:(.+)$/.exec(text)?.[1];const low=text.toLowerCase();
  const hit=choices.find(({r})=>old?r.id===old:r.qrCode?.toLowerCase()===low||r.code.toLowerCase()===low);
  if(!hit){error=`No rack here has the code “${text}”.`;beep(false);return}
  beep(true);camera=false;pick(hit.r.id);toast.success(`Rack ${hit.r.name} selected`,{duration:1500});
 }
</script>
<div class={['grid min-w-0 gap-1.5',cls]}>
 <span class="label">{label}</span>
 <div class="flex min-w-0 gap-1.5">
  <div class="min-w-0 flex-1"><Combobox {options} bind:value label={label} placeholder="No rack · search or scan" onchange={pick}/></div>
  {#if value}<Button type="button" variant="ghost" size="icon" aria-label="No rack" title="No rack" onclick={()=>pick('')}><X/></Button>{/if}
  <Button type="button" variant={camera?'default':'outline'} size="icon" aria-label={camera?'Stop scanning the rack':'Scan the rack'} title={camera?'Stop scanning':'Scan the rack’s QR label'} onclick={()=>{camera=!camera;error=''}}><Camera/></Button>
 </div>
 {#if camera}<div class="w-full max-w-xs">{#await import('./QrScanner.svelte') then { default: QrScanner }}<QrScanner continuous onscan={scanned}/>{/await}</div>{/if}
 {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
</div>
