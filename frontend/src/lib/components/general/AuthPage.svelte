<script lang="ts">
 import { untrack } from 'svelte';
 import { ArrowLeft, ArrowRight, MailCheck, ShieldCheck, Gem, Warehouse, ReceiptText, Building2 } from '@lucide/svelte';
 import { Spinner } from '$lib/components/ui/spinner';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import PinPad from './PinPad.svelte';
 import LanguageSwitch from './LanguageSwitch.svelte';
 import ThemeSwitch from './ThemeSwitch.svelte';
 import { prove } from '$lib/devicekey';
 import { api, type AuthResponse, type Reply } from '$lib/api';
 import { go } from '$lib/router.svelte';
 import { businessTypes, stateOf, type GSTSetup, type PinStatus } from '$lib/types';
 import StatePicker from './StatePicker.svelte';
 import IndustryPicker from './IndustryPicker.svelte';
 import GstSetupFields from './GstSetupFields.svelte';
 import { industries, industryByKey, startGST, type IndustryKey } from '$lib/industry';
 import { patterns, upper, validPhone, validGSTIN, titleWords, title } from '$lib/validate';
 let {mode, authenticate}:{mode:'login'|'register'|'forgot';authenticate:(r:AuthResponse)=>Promise<void>}=$props();
 // M-Pin: a device with M-Pins asks for one instead of the password (pins.rs). It lists the companies added to this device (Settings →
 // Devices), the one worked in last first; each has its own 6-digit M-Pin here, sent the moment the sixth digit is in, signed with this
 // browser's device key. Use password instead shows the form.
 let device=$state<PinStatus|null>(null);let usePassword=$state(false);let pinValue=$state('');let pinCompany=$state('');
 function loadDevice(){return api<Reply<PinStatus>>('/auth/mpin').then(r=>{device=r.data;if(!r.data.companies?.some(p=>p.id===pinCompany))pinCompany=r.data.companies?.[0]?.id??'';if(!r.data.set)usePassword=true}).catch(()=>device=null)}
 $effect(()=>{if(mode==='login')void loadDevice()});
 let pinMode=$derived(mode==='login'&&!!device?.set&&!usePassword);
 let pinCompanies=$derived(device?.companies??[]);
 let chosenPin=$derived(pinCompanies.find(p=>p.id===pinCompany)??pinCompanies[0]);
 const initials=(s='')=>s.split(/\s+/).map(w=>w[0]).join('').slice(0,2).toUpperCase();
 // An M-Pin gone (removed, expired, too many wrong tries, a lost device key) or a company no longer on the account: ask again what this
 // device offers; with nothing left the password form shows.
 function pinLogin(pin:string){const company=chosenPin?.id??'';void run(async()=>{try{await authenticate(await api<AuthResponse>('/auth/mpin','POST',{company,mpin:pin,...(await prove('signin',company)),keep:keepable&&keep}))}catch(err){pinValue='';const status=(err as {status?:number}).status;if(status===423)keepable=true;if(status===404||status===410)void loadDevice();throw err}})}
 function forgetPin(){void run(async()=>{const r=await api<Reply>('/auth/mpin','DELETE');toast.success(r.message);device={set:false};usePassword=true})}
 let busy=$state(false);let error=$state('');let notice=$state('');
 // Register: three steps; the values stay while moving between them.
 let step=$state(1);
 let biz=$state({company:'',slug:'',businessType:'Retailer',industry:'' as IndustryKey|'',worksIn:'general',countBy:'g',phone:'',gstin:'',pan:'',address:'',city:'',state:'Gujarat',pincode:'',name:'',username:'',email:'',password:'',confirm:'',otp:''});
 let slugEdited=$state(false);
 // What kind of business it is (IndustryPicker): jewellery works in gold or silver, any other in General (no touch or fine). Its GST setup
 // starts as the industry's and follows a change of industry until the owner changes it; with no GSTIN it starts Not registered.
 let gst=$state<GSTSetup>(startGST(industries[industries.length-1],'none'));let gstTouched=$state(false);
 let industry=$derived(industryByKey(biz.industry));
 $effect(()=>{const ind=industry,has=!!biz.gstin.trim();untrack(()=>{if(ind&&!gstTouched)gst=startGST(ind,has?'':'none');else if(!has&&gst.scheme!=='none')gst={...gst,scheme:'none'};else if(has&&gst.scheme==='none')gst={...gst,scheme:''}})});
 // Forgot password
 let reset=$state({email:'',otp:'',password:'',confirm:''});let codeSent=$state(false);
 const slugFrom=(s:string)=>s.toLowerCase().replace(/[^a-z0-9]+/g,'-').replace(/^-+|-+$/g,'').slice(0,50);
 async function run(fn:()=>Promise<void>){busy=true;error='';try{await fn()}catch(e){error=(e as Error).message}finally{busy=false}}
 // An account waiting to be deleted refuses sign-in (423) until Keep my account is ticked, which stops the deletion.
 let keepable=$state(false);let keep=$state(false);
 // Private company selected-devices approval wait state.
 let pendingApproval=$state<{requestId:string;secret:string;companyName:string;deviceName:string}|null>(null);
 $effect(()=>{
  const p=pendingApproval;
  if(!p)return;
  let active=true;
  let timer:ReturnType<typeof setTimeout>|undefined;
  const poll=async()=>{
   try{
    const res=await api<AuthResponse&{approvalRequired?:boolean}>('/auth/login-approval','POST',{requestId:p.requestId,secret:p.secret});
    if(!active)return;
    if(res.approvalRequired){timer=setTimeout(poll,2000);return}
    pendingApproval=null;
    await authenticate(res);
   }catch(err){
    if(!active)return;
    pendingApproval=null;
    error=(err as Error).message;
   }
  };
  timer=setTimeout(poll,2000);
  return ()=>{active=false;if(timer)clearTimeout(timer)};
 });
 function login(e:SubmitEvent){e.preventDefault();const f=Object.fromEntries(new FormData(e.currentTarget as HTMLFormElement));
  void run(async()=>{try{const res=await api<AuthResponse&{approvalRequired?:boolean;requestId?:string;secret?:string;companyName?:string;deviceName?:string}>('/auth/login','POST',{...f,keep:keepable&&keep});
   if(res.approvalRequired&&res.requestId&&res.secret){pendingApproval={requestId:res.requestId,secret:res.secret,companyName:res.companyName||'this company',deviceName:res.deviceName||'this device'};return}
   await authenticate(res)}catch(err){if((err as {status?:number}).status===423)keepable=true;throw err}})}
 function next(e:SubmitEvent){e.preventDefault();error='';
  if(step===1){if(!industry){error='Choose what kind of business it is: jewellery, clothing, catering…';return}if(industry.gold&&biz.worksIn!=='gold'&&biz.worksIn!=='silver'){error='A jewellery business works in gold or silver: choose one.';return}if(!biz.gstin.trim()!==(gst.scheme==='none')){error=biz.gstin.trim()?'A business with a GSTIN is registered for GST: choose Regular or Composition.':'Enter the GSTIN, or set GST registration to Not registered.';return}if(!stateOf(biz.state)){error='State: choose the state from the list.';return}if(!validPhone(biz.phone)){error='Enter a valid business phone number: 7–15 digits.';return}if(!validGSTIN(biz.gstin)){error='GSTIN must be 15 characters, like 24ABCDE1234F1Z5.';return}step=2;return}
  if(step===2){if(biz.password!==biz.confirm){error='The two passwords do not match.';return}void registerCode().then(sent=>{if(sent)step=3});return}
  void run(async()=>{const {confirm:_,...details}=biz;await authenticate(await api<AuthResponse>('/auth/register','POST',{...details,gst,company:titleWords(details.company),name:titleWords(details.name),city:titleWords(details.city),state:titleWords(details.state)}))})}
 async function sendCode(purpose:'register'|'reset',email:string,details={}){let sent=false;await run(async()=>{const payload=purpose==='reset'?{...details,login:email.trim(),email:email.includes('@')?email.trim():'',purpose}:{...details,email,purpose};const r=await api<Reply>('/auth/otp','POST',payload);notice=r.message;sent=true});return sent}
 // A taken username, company ID or GSTIN is refused here, before a code is emailed.
 const registerCode=()=>sendCode('register',biz.email,{username:biz.username,slug:biz.slug,gstin:biz.gstin});
 function forgot(e:SubmitEvent){e.preventDefault();error='';
  if(!codeSent){void sendCode('reset',reset.email).then(sent=>codeSent=sent);return}
  if(reset.password!==reset.confirm){error='The two passwords do not match.';return}
  void run(async()=>{const {confirm:_,email:target,...rest}=reset;const r=await api<Reply>('/auth/reset','POST',{...rest,login:target.trim(),email:target.includes('@')?target.trim():''});toast.success(r.message);go('/login')})}
 $effect(()=>{if(!slugEdited)biz.slug=slugFrom(biz.company)});
 $effect(()=>{void mode;error='';notice='';step=1;codeSent=false});
</script>

<div class="grid min-h-dvh pt-(--titlebar-h) lg:grid-cols-[minmax(0,1fr)_minmax(0,1.1fr)]">
 <aside class="hidden flex-col justify-between bg-black p-10 text-white lg:flex">
  <a href="/" class="flex items-center gap-2.5 hover:opacity-85 transition"><img src="/brand.svg" alt="" class="size-8 invert"/><span class="text-lg font-semibold">AnnexOne</span><span class="label ml-2 text-white/60">← Home</span></a>
  <div class="grid max-w-md gap-8">
   <h1 class="text-4xl leading-tight font-semibold tracking-tight">Your whole business in one place: jewellery, clothing, catering and every trade.</h1>
   <ul class="grid gap-4 text-sm text-white/80">
    <li class="flex gap-3"><ReceiptText class="size-5 shrink-0"/>Invoices, estimates, orders, payments and stock for any trade, by weight or by piece.</li>
    <li class="flex gap-3"><Gem class="size-5 shrink-0"/>Gold and silver built in: stock by touch, fine metal, fine cuts and live rates.</li>
    <li class="flex gap-3"><Warehouse class="size-5 shrink-0"/>Racks with QR labels at your paper size; scan a product to stock a rack.</li>
    <li class="flex gap-3"><ShieldCheck class="size-5 shrink-0"/>Email-verified accounts, roles, daily backups and a full activity log.</li>
   </ul>
  </div>
  <p class="text-xs text-white/50">© {new Date().getFullYear()} AnnexOne</p>
 </aside>
 <main class="relative flex items-center justify-center px-4 py-10 sm:px-8">
  <div class="absolute top-3 right-3 flex items-center gap-1"><ThemeSwitch/><LanguageSwitch label/></div>
  <div class="grid w-full max-w-md gap-6">
   <a href="/" class="flex items-center gap-2 lg:hidden hover:opacity-85 transition"><img src="/brand.svg" alt="" class="size-7"/><span class="text-base font-semibold">AnnexOne</span><span class="label ml-2">← Home</span></a>
   {#if pinMode&&device}
    <!-- This device has M-Pins: each company added to it signs in with its own, here only. -->
    <div class="grid justify-items-center gap-2 text-center">
     <span class="grid size-16 place-items-center rounded-full bg-black text-xl font-semibold text-white">{initials(device.name)||'AO'}</span>
     <h2 class="mt-2 text-2xl font-semibold tracking-tight">Welcome back, {device.name?.split(/\s+/)[0]}</h2>
     <p class="label text-sm">{chosenPin?`Enter the M-Pin of ${chosenPin.name}`:'Enter your M-Pin'}</p>
    </div>
    {#if pinCompanies.length>1}<div class="flex flex-wrap justify-center gap-1.5" role="radiogroup" aria-label="Company to sign in to">{#each pinCompanies as p (p.id)}<button type="button" role="radio" aria-checked={p.id===chosenPin?.id} disabled={busy} title={p.name} class={['inline-flex max-w-52 items-center gap-1.5 rounded-full border px-3 py-1 text-sm font-medium',p.id===chosenPin?.id?'border-black bg-black text-white':'hover:bg-muted']} onclick={()=>{pinCompany=p.id;pinValue='';error=''}}><Building2 class="size-3.5 shrink-0"/><span class="truncate">{p.name}</span></button>{/each}</div>
    {:else if chosenPin}<div class="flex justify-center"><span class="inline-flex max-w-full items-center gap-1.5 rounded-full border px-3 py-1 text-sm font-medium"><Building2 class="size-3.5 shrink-0"/><span class="truncate">{chosenPin.name}</span></span></div>{/if}
    {#key chosenPin?.id}<PinPad bind:value={pinValue} {busy} label={chosenPin?`M-Pin of ${chosenPin.name}`:'M-Pin'} done={pinLogin}/>{/key}
    {#if keepable}<label class="flex items-center gap-2 rounded-md border p-3 text-sm font-medium"><Checkbox bind:checked={keep}/>Keep my account: stop its deletion, then enter the M-Pin again</label>{/if}
    {#if error}<p class="text-destructive text-center" role="alert">{error}</p>{:else if busy}<p class="label text-center">Signing in…</p>{/if}
    {#if chosenPin?.expiresAt}{const left=$derived(Math.ceil((Date.parse(chosenPin.expiresAt)-Date.now())/86400000))}{#if left<=7}<p class="text-center text-xs font-medium text-amber-700" role="status">This M-Pin expires {left<=0?'today':left===1?'tomorrow':`in ${left} days`}: change it under Settings → Devices. M-Pins are changed every 60 days.</p>{/if}{/if}
    <p class="label text-center text-xs">Forgot it? Sign in with your password, then set a new one under Settings → Devices. Five wrong tries remove it from this device.</p>
    <div class="flex flex-wrap items-center justify-between gap-2 text-sm"><Button variant="link" size="sm" class="h-auto p-0 text-current underline font-medium" disabled={busy} onclick={()=>{usePassword=true;error=''}}>Use password instead</Button><Button variant="link" size="sm" class="h-auto p-0 text-current underline label" disabled={busy} onclick={forgetPin} title="Removes every M-Pin of this device; it then signs in with the password">Forget this device</Button></div>
   {:else if mode==='login'&&pendingApproval}
    <div class="grid gap-4 rounded-xl border p-6 text-center">
     <div class="mx-auto grid size-12 place-items-center rounded-full bg-amber-500/10 text-amber-600"><Spinner class="size-6"/></div>
     <div class="grid gap-1">
      <h2 class="text-2xl font-semibold tracking-tight">Waiting for approval</h2>
      <p class="label text-sm">This device (<strong>{pendingApproval.deviceName}</strong>) is not in the selected devices list of <strong>{pendingApproval.companyName}</strong>. Accept or Block the login request in any already signed-in tab.</p>
     </div>
     <Button type="button" variant="outline" onclick={()=>{pendingApproval=null;error=''}}>Cancel</Button>
    </div>
   {:else if mode==='login'}
    <div><h2 class="text-2xl font-semibold tracking-tight">Sign in</h2><p class="label mt-1 text-sm">Welcome back. Use your email or username, and your password: it opens the company you registered. A company with a password of its own opens with that password; the others open with the M-Pin each one has on this device (Settings → Devices).</p></div>
    {#if device?.expired}<p class="rounded-md border border-amber-500/40 bg-amber-500/10 p-3 text-sm text-amber-800" role="status">The M-Pin on this device expired: M-Pins are changed every 60 days. Sign in with your password, then set a new one under Settings → Devices.</p>{/if}
    <form class="grid gap-4" onsubmit={login}>
     <label class="grid gap-1.5"><span class="label">Email or username</span><Input name="login" required maxlength={254} autocapitalize="none" autocomplete="username" autofocus/></label>
     <label class="grid gap-1.5"><span class="flex justify-between"><span class="label">Password</span><a href="/forgot-password" class="label underline underline-offset-2">Forgot password?</a></span><Input name="password" type="password" required maxlength={72} autocomplete="current-password"/></label>
     {#if keepable}<label class="flex items-center gap-2 rounded-md border p-3 text-sm font-medium"><Checkbox bind:checked={keep}/>Keep my account: stop its deletion</label>{/if}
     {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
     <Button type="submit" size="lg" disabled={busy}>{busy?'Signing in…':'Sign in'}<ArrowRight data-icon="inline-end"/></Button>
    </form>
    {#if device?.set}<Button variant="link" size="sm" class="h-auto p-0 text-current underline label justify-self-start" onclick={()=>{usePassword=false;error=''}}>Sign in with an M-Pin instead</Button>{/if}
    <p class="label text-sm">New to AnnexOne? <a href="/register" class="font-medium text-black underline underline-offset-2">Register your business</a></p>
   {:else if mode==='register'}
    <div><h2 class="text-2xl font-semibold tracking-tight">Register your business</h2><p class="label mt-1 text-sm">Step {step} of 3 · {['Business details','Owner account','Verify email'][step-1]}</p>
     <div class="mt-3 grid grid-cols-3 gap-1.5" aria-hidden="true">{#each [1,2,3] as s}<span class={['h-1 rounded-full',s<=step?'bg-black':'bg-muted']}></span>{/each}</div></div>
    <form class="grid gap-4" onsubmit={next}>
     {#if step===1}
      <label class="grid gap-1.5"><span class="label">Business name</span><Input bind:value={biz.company} oninput={title} required minlength={2} maxlength={100} autocomplete="organization"/></label>
      <!-- Jewellery works in gold or silver; the rest in General, counted by weight or by piece (Settings → Metal and weights changes it later). -->
      <IndustryPicker bind:industry={biz.industry} bind:worksIn={biz.worksIn} bind:countBy={biz.countBy} label="What kind of business is it?"/>
      <div class="grid gap-4 sm:grid-cols-2">
       <label class="grid gap-1.5"><span class="label">Company ID (for sign-in links)</span><Input bind:value={biz.slug} oninput={()=>slugEdited=true} required pattern={patterns.slug} minlength={3} maxlength={50} autocapitalize="none" placeholder="annex-jewellers"/></label>
       <label class="grid gap-1.5"><span class="label">Business type</span><NativeSelect class="w-full" bind:value={biz.businessType}>{#each businessTypes as t}<option>{t}</option>{/each}</NativeSelect></label>
       <label class="grid gap-1.5"><span class="label">Business phone</span><Input bind:value={biz.phone} type="tel" required pattern={patterns.phone} autocomplete="tel" placeholder="+91 98765 43210"/></label>
       <label class="grid gap-1.5"><span class="label">GSTIN (optional)</span><Input bind:value={biz.gstin} oninput={upper} pattern={patterns.gstin} maxlength={15} placeholder="24ABCDE1234F1Z5"/></label>
       <label class="grid gap-1.5"><span class="label">PAN (optional)</span><Input bind:value={biz.pan} oninput={upper} pattern={patterns.pan} maxlength={10} placeholder="ABCDE1234F"/></label>
       <label class="grid gap-1.5"><span class="label">PIN code</span><Input bind:value={biz.pincode} required pattern={patterns.pincode} inputmode="numeric" maxlength={6} autocomplete="postal-code"/></label>
      </div>
      {#if industry}<fieldset class="grid gap-2 rounded-2xl border p-3" onchangecapture={()=>gstTouched=true} onclickcapture={e=>{if((e.target as HTMLElement).closest('button'))gstTouched=true}}><legend class="px-1 text-sm font-medium">GST setup</legend><GstSetupFields bind:gst {industry} gstin={biz.gstin}/></fieldset>{/if}
      <label class="grid gap-1.5"><span class="label">Address</span><Input bind:value={biz.address} required minlength={5} maxlength={500} autocomplete="street-address"/></label>
      <div class="grid gap-4 sm:grid-cols-2">
       <label class="grid gap-1.5"><span class="label">City</span><Input bind:value={biz.city} oninput={title} required minlength={2} maxlength={80} autocomplete="address-level2"/></label>
       <div class="grid gap-1.5"><span class="label">State</span><StatePicker bind:value={biz.state}/></div>
      </div>
     {:else if step===2}
      <label class="grid gap-1.5"><span class="label">Your full name</span><Input bind:value={biz.name} oninput={title} required minlength={2} maxlength={100} autocomplete="name" autofocus/></label>
      <label class="grid gap-1.5"><span class="label">Username: sign in with it, and other businesses find you by it. It cannot change later.</span><Input bind:value={biz.username} required pattern={patterns.username} minlength={3} maxlength={30} autocapitalize="none" autocomplete="username" placeholder="ramesh.patel" title="3–30 letters, numbers, dots, hyphens or underscores"/></label>
      <label class="grid gap-1.5"><span class="label">Email (we send a code to verify it)</span><Input bind:value={biz.email} type="email" required maxlength={254} autocomplete="email"/></label>
      <label class="grid gap-1.5"><span class="label">Password (8–72 characters)</span><Input bind:value={biz.password} type="password" required minlength={8} maxlength={72} autocomplete="new-password"/></label>
      <label class="grid gap-1.5"><span class="label">Confirm password</span><Input bind:value={biz.confirm} type="password" required minlength={8} maxlength={72} autocomplete="new-password"/></label>
     {:else}
      <div class="flex gap-3 rounded-md border p-3"><MailCheck class="size-5 shrink-0"/><p>{notice||`Enter the 6-digit code we emailed to ${biz.email}.`}</p></div>
      <label class="grid gap-1.5"><span class="label">Verification code</span><Input bind:value={biz.otp} required pattern={patterns.otp} inputmode="numeric" maxlength={6} autocomplete="one-time-code" autofocus class="text-center text-lg tracking-[0.5em]"/></label>
      <Button variant="link" size="sm" class="h-auto p-0 text-current underline label justify-self-start" disabled={busy} onclick={registerCode}>Send a new code</Button>
     {/if}
     {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
     <div class="flex gap-2">{#if step>1}<Button type="button" variant="outline" size="lg" onclick={()=>{step--;error=''}}><ArrowLeft data-icon="inline-start"/>Back</Button>{/if}<Button type="submit" size="lg" class="flex-1" disabled={busy}>{busy?'Please wait…':step===1?'Continue':step===2?'Email me a code':'Create company'}{#if !busy}<ArrowRight data-icon="inline-end"/>{/if}</Button></div>
    </form>
    <p class="label text-sm">Already registered? <a href="/login" class="font-medium text-black underline underline-offset-2">Sign in</a></p>
   {:else}
    <div><h2 class="text-2xl font-semibold tracking-tight">Reset your password</h2><p class="label mt-1 text-sm">{codeSent?'Enter the code from the email and choose a new password.':'Enter your account email or company username to receive a 6-digit code on the account email.'}</p></div>
    <form class="grid gap-4" onsubmit={forgot}>
     <label class="grid gap-1.5"><span class="label">Email or company username</span><Input bind:value={reset.email} type="text" required maxlength={254} autocapitalize="none" autocomplete="username" placeholder="you@example.com or company.username" readonly={codeSent}/></label>
     {#if codeSent}
      {#if notice}<div class="flex gap-3 rounded-md border p-3"><MailCheck class="size-5 shrink-0"/><p>{notice}</p></div>{/if}
      <label class="grid gap-1.5"><span class="label">Verification code</span><Input bind:value={reset.otp} required pattern={patterns.otp} inputmode="numeric" maxlength={6} autocomplete="one-time-code" class="text-center text-lg tracking-[0.5em]"/></label>
      <label class="grid gap-1.5"><span class="label">New password (8–72 characters)</span><Input bind:value={reset.password} type="password" required minlength={8} maxlength={72} autocomplete="new-password"/></label>
      <label class="grid gap-1.5"><span class="label">Confirm new password</span><Input bind:value={reset.confirm} type="password" required minlength={8} maxlength={72} autocomplete="new-password"/></label>
     {/if}
     {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
     <Button type="submit" size="lg" disabled={busy}>{busy?'Please wait…':codeSent?'Change password':'Email me a code'}</Button>
     {#if codeSent}<Button variant="link" size="sm" class="h-auto p-0 text-current underline label justify-self-start" disabled={busy} onclick={()=>sendCode('reset',reset.email)}>Send a new code</Button>{/if}
    </form>
    <p class="label text-sm"><a href="/login" class="font-medium text-black underline underline-offset-2">Back to sign in</a></p>
   {/if}
  </div>
 </main>
</div>
