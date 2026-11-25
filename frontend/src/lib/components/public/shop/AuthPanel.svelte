<script lang="ts">
 import { Building2, IdCard, LogIn, UserPlus } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { pub } from '$lib/api';
 import { patterns, title, validEmail, validPhone } from '$lib/validate';
 import type { Visitor } from '$lib/types';
 // Signing in on a shop, which an order needs (backend shoppers.go): a shop account of this business (its phone or email and
 // password), a new one made here, the customer ID the business gave, or an AnnexOne account. done gets who signed in.
 let {token,seller,done,start='in'}:{token:string;seller:string;done:(v:Visitor)=>void;start?:'in'|'up'}=$props();
 let mode=$state<'in'|'up'|'customer'|'annex'>((()=>start)());
 let login=$state('');let password=$state('');let again=$state('');let busy=$state(false);let error=$state('');
 let me=$state({name:'',phone:'',email:''});
 const go=(m:typeof mode)=>{mode=m;error='';password='';again=''};
 async function signIn(e:SubmitEvent){e.preventDefault();busy=true;error='';
  try{const r=await pub<Visitor>(`/links/${token}/sign-in`,'POST',{way:mode==='in'?'shop':mode,login,password});password='';toast.success(r.message);done(r.data)}catch(err){error=(err as Error).message}finally{busy=false}}
 async function signUp(e:SubmitEvent){e.preventDefault();error='';
  if(!validPhone(me.phone.trim())){error='Enter a valid phone number.';return}
  if(me.email.trim()&&!validEmail(me.email.trim())){error='Enter a valid email with a supported domain (Gmail, Yahoo, Microsoft, anxme.in), or leave it blank.';return}
  if(password.length<8){error='A password is at least 8 characters.';return}
  if(password!==again){error='The two passwords do not match.';return}
  busy=true;try{const r=await pub<Visitor>(`/links/${token}/sign-up`,'POST',{...me,password});password='';again='';toast.success(r.message);done(r.data)}catch(err){error=(err as Error).message}finally{busy=false}}
</script>

<div class="grid gap-4">
 {#if mode==='in'||mode==='up'}
  <div class="grid grid-cols-2 gap-1 rounded-lg bg-muted p-1" role="tablist" aria-label="Account">
   {#each [{m:'in' as const,label:'Sign in',Icon:LogIn},{m:'up' as const,label:'Create account',Icon:UserPlus}] as {m,label,Icon} (m)}<button type="button" role="tab" aria-selected={mode===m} class={['inline-flex items-center justify-center gap-1.5 rounded-md px-3 py-2 text-sm font-medium transition',mode===m?'bg-white shadow-sm':'text-muted-foreground hover:text-black']} onclick={()=>go(m)}><Icon class="size-4"/>{label}</button>{/each}
  </div>
 {/if}
 {#if mode==='up'}
  <form class="grid gap-3" onsubmit={signUp}>
   <p class="label">Make your account with {seller} to order, follow every order and pay from any device.</p>
   <label class="field"><span class="label">Your name</span><Input bind:value={me.name} required minlength={2} maxlength={100} oninput={title} autocomplete="name"/></label>
   <div class="grid gap-3 sm:grid-cols-2">
    <label class="field"><span class="label">Phone</span><Input bind:value={me.phone} type="tel" required pattern={patterns.phone} autocomplete="tel"/></label>
    <label class="field"><span class="label">Email (optional)</span><Input bind:value={me.email} type="email" maxlength={254} autocomplete="email"/></label>
    <label class="field"><span class="label">Password</span><Input bind:value={password} type="password" required minlength={8} maxlength={72} autocomplete="new-password"/></label>
    <label class="field"><span class="label">The same again</span><Input bind:value={again} type="password" required minlength={8} maxlength={72} autocomplete="new-password"/></label>
   </div>
   {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
   <Button type="submit" size="lg" disabled={busy}><UserPlus data-icon="inline-start"/>{busy?'Making your account…':'Create account'}</Button>
  </form>
 {:else}
  <form class="grid gap-3" onsubmit={signIn}>
   <p class="label">{mode==='in'?`Sign in with the phone or email of your account with ${seller}.`:mode==='customer'?`Use the user ID and password ${seller} gave you.`:'Your AnnexOne account signs you in here only. It opens nothing else, and the business never sees your password.'}</p>
   <label class="field"><span class="label">{mode==='in'?'Phone or email':mode==='customer'?'User ID':'Email or username'}</span><Input bind:value={login} required maxlength={254} autocapitalize="none" autocomplete="username"/></label>
   <label class="field"><span class="label">Password</span><Input bind:value={password} type="password" required maxlength={72} autocomplete="current-password"/></label>
   {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
   <Button type="submit" size="lg" disabled={busy}><LogIn data-icon="inline-start"/>{busy?'Checking…':'Sign in'}</Button>
   {#if mode!=='in'}<button type="button" class="label justify-self-center hover:text-black" onclick={()=>go('in')}>Back to your shop account</button>{/if}
  </form>
 {/if}
 <div class="grid gap-2 border-t pt-3">
  <span class="label text-center">Or sign in with</span>
  <div class="grid grid-cols-2 gap-2">
   <Button variant={mode==='customer'?'default':'outline'} size="sm" onclick={()=>go('customer')}><IdCard data-icon="inline-start"/>Customer ID</Button>
   <Button variant={mode==='annex'?'default':'outline'} size="sm" onclick={()=>go('annex')}><Building2 data-icon="inline-start"/>AnnexOne</Button>
  </div>
 </div>
</div>
