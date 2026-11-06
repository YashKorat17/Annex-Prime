<script lang="ts">
 import { Delete } from '@lucide/svelte';
 // A phone-style number pad for an M-Pin. The dots show how many digits are in; the keyboard's digits, Backspace and
 // Enter work too. When the length is known, the last digit sends it; otherwise (4 to 6 digits) Enter does.
 let {value=$bindable(''),length,busy=false,done,label='M-Pin'}:{value?:string;length?:number;busy?:boolean;done:(pin:string)=>void;label?:string}=$props();
 let max=$derived(length||6);
 let slots=$derived(length||Math.max(4,value.length));
 function press(d:string){if(busy||value.length>=max)return;value+=d;if(length&&value.length===length)done(value)}
 function back(){if(!busy)value=value.slice(0,-1)}
 function key(e:KeyboardEvent){
  if((e.target as HTMLElement).closest?.('input,textarea,select,[contenteditable]')||e.ctrlKey||e.metaKey||e.altKey)return;
  if(/^[0-9]$/.test(e.key)){e.preventDefault();press(e.key)}
  else if(e.key==='Backspace'){e.preventDefault();back()}
  else if(e.key==='Enter'&&value.length>=4&&!busy){e.preventDefault();done(value)}
 }
</script>
<svelte:window onkeydown={key}/>
<div class="grid justify-items-center gap-7">
 <div class="flex h-4 items-center gap-3.5" role="status" aria-label={`${label}: ${value.length} digit${value.length===1?'':'s'} entered`}>
  {#each {length:slots} as _,i}<span class={['size-3.5 rounded-full border-2 border-black transition-colors duration-100',i<value.length&&'bg-black']}></span>{/each}
 </div>
 <div class="grid w-full max-w-68 grid-cols-3 gap-x-5 gap-y-3.5" aria-label={`${label} keypad`} role="group">
  {#each ['1','2','3','4','5','6','7','8','9'] as d}<button type="button" class="pad-key" disabled={busy} onclick={()=>press(d)}>{d}</button>{/each}
  <span></span>
  <button type="button" class="pad-key" disabled={busy} onclick={()=>press('0')}>0</button>
  <button type="button" class="pad-key border-transparent bg-transparent" disabled={busy||!value} aria-label="Delete the last digit" onclick={back}><Delete class="size-6"/></button>
 </div>
</div>
