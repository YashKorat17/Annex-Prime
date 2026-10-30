<script lang="ts">
 import { ArrowLeft, ArrowRight, MailCheck, ShieldCheck, Gem, Warehouse, ReceiptText } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { api, type AuthResponse, type Reply } from '$lib/api';
 import { go } from '$lib/router.svelte';
 import { businessTypes } from '$lib/types';
 import { patterns, upper, validPhone, validGSTIN, titleWords, title } from '$lib/validate';
 let {mode, authenticate}:{mode:'login'|'register'|'forgot';authenticate:(r:AuthResponse)=>Promise<void>}=$props();
 const states=['Andhra Pradesh','Arunachal Pradesh','Assam','Bihar','Chhattisgarh','Goa','Gujarat','Haryana','Himachal Pradesh','Jharkhand','Karnataka','Kerala','Madhya Pradesh','Maharashtra','Manipur','Meghalaya','Mizoram','Nagaland','Odisha','Punjab','Rajasthan','Sikkim','Tamil Nadu','Telangana','Tripura','Uttar Pradesh','Uttarakhand','West Bengal','Andaman And Nicobar Islands','Chandigarh','Dadra And Nagar Haveli And Daman And Diu','Delhi','Jammu And Kashmir','Ladakh','Lakshadweep','Puducherry'];
 let busy=$state(false);let error=$state('');let notice=$state('');
 // Login
 let needSlug=$state(false);
 // Register: three steps; the values stay while moving between them.
 let step=$state(1);
 let biz=$state({company:'',slug:'',businessType:'Retailer',phone:'',gstin:'',pan:'',address:'',city:'',state:'Gujarat',pincode:'',name:'',email:'',password:'',confirm:'',otp:''});
 let slugEdited=$state(false);
 // Forgot password
 let reset=$state({email:'',slug:'',otp:'',password:'',confirm:''});let codeSent=$state(false);
 const slugFrom=(s:string)=>s.toLowerCase().replace(/[^a-z0-9]+/g,'-').replace(/^-+|-+$/g,'').slice(0,50);
 async function run(fn:()=>Promise<void>){busy=true;error='';try{await fn()}catch(e){error=(e as Error).message}finally{busy=false}}
 function login(e:SubmitEvent){e.preventDefault();const f=Object.fromEntries(new FormData(e.currentTarget as HTMLFormElement));void run(async()=>{try{await authenticate(await api<AuthResponse>('/auth/login','POST',f))}catch(err){if((err as Error).message.includes('company ID'))needSlug=true;throw err}})}
 function next(e:SubmitEvent){e.preventDefault();error='';
  if(step===1){if(!validPhone(biz.phone)){error='Enter a valid business phone number: 7–15 digits.';return}if(!validGSTIN(biz.gstin)){error='GSTIN must be 15 characters, like 24ABCDE1234F1Z5.';return}step=2;return}
  if(step===2){if(biz.password!==biz.confirm){error='The two passwords do not match.';return}void sendCode('register',biz.email).then(sent=>{if(sent)step=3});return}
  void run(async()=>{const {confirm:_,...details}=biz;await authenticate(await api<AuthResponse>('/auth/register','POST',{...details,company:titleWords(details.company),name:titleWords(details.name),city:titleWords(details.city),state:titleWords(details.state)}))})}
 async function sendCode(purpose:'register'|'reset',email:string){let sent=false;await run(async()=>{const r=await api<Reply>('/auth/otp','POST',{email,purpose});notice=r.message;sent=true});return sent}
 function forgot(e:SubmitEvent){e.preventDefault();error='';
  if(!codeSent){void sendCode('reset',reset.email).then(sent=>codeSent=sent);return}
  if(reset.password!==reset.confirm){error='The two passwords do not match.';return}
  void run(async()=>{const {confirm:_,...input}=reset;const r=await api<Reply>('/auth/reset','POST',input);toast.success(r.message);go('/login')})}
 $effect(()=>{if(!slugEdited)biz.slug=slugFrom(biz.company)});
 $effect(()=>{void mode;error='';notice='';step=1;codeSent=false});
</script>

<div class="grid min-h-dvh lg:grid-cols-[minmax(0,1fr)_minmax(0,1.1fr)]">
 <aside class="hidden flex-col justify-between bg-black p-10 text-white lg:flex">
  <div class="flex items-center gap-2.5"><img src="/brand.svg" alt="" class="size-8 invert"/><span class="text-lg font-semibold">AnnexPrime</span></div>
  <div class="grid max-w-md gap-8">
   <h1 class="text-4xl leading-tight font-semibold tracking-tight">Gold and silver business, weighed to the milligram.</h1>
   <ul class="grid gap-4 text-sm text-white/80">
    <li class="flex gap-3"><Gem class="size-5 shrink-0"/>Stock by touch, metal stock of fine gold and silver, low-stock alerts.</li>
    <li class="flex gap-3"><ReceiptText class="size-5 shrink-0"/>Weight-based invoices, estimates, orders, payments and fine cuts.</li>
    <li class="flex gap-3"><Warehouse class="size-5 shrink-0"/>Racks with 4 × 6 QR sheets; scan a product to stock a rack.</li>
    <li class="flex gap-3"><ShieldCheck class="size-5 shrink-0"/>Email-verified accounts, roles, daily backups and a full activity log.</li>
   </ul>
  </div>
  <p class="text-xs text-white/50">© {new Date().getFullYear()} AnnexPrime</p>
 </aside>
 <main class="flex items-center justify-center px-4 py-10 sm:px-8">
  <div class="grid w-full max-w-md gap-6">
   <div class="flex items-center gap-2 lg:hidden"><img src="/brand.svg" alt="" class="size-7"/><span class="text-base font-semibold">AnnexPrime</span></div>
   {#if mode==='login'}
    <div><h2 class="text-2xl font-semibold tracking-tight">Sign in</h2><p class="label mt-1 text-sm">Welcome back. Use the email and password of your company account.</p></div>
    <form class="grid gap-4" onsubmit={login}>
     <label class="grid gap-1.5"><span class="label">Email</span><Input name="email" type="email" required maxlength={254} autocomplete="username" autofocus/></label>
     <label class="grid gap-1.5"><span class="flex justify-between"><span class="label">Password</span><a href="/forgot-password" class="label underline underline-offset-2">Forgot password?</a></span><Input name="password" type="password" required maxlength={72} autocomplete="current-password"/></label>
     {#if needSlug}<label class="grid gap-1.5"><span class="label">Company ID (this email is in more than one company)</span><Input name="slug" required pattern={patterns.slug} minlength={3} maxlength={50} autocapitalize="none" placeholder="annex-jewellers"/></label>
     {:else}<button type="button" class="label justify-self-start underline underline-offset-2" onclick={()=>needSlug=true}>Sign in to a specific company</button>{/if}
     {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
     <Button type="submit" size="lg" disabled={busy}>{busy?'Signing in…':'Sign in'}<ArrowRight data-icon="inline-end"/></Button>
    </form>
    <p class="label text-sm">New to AnnexPrime? <a href="/register" class="font-medium text-black underline underline-offset-2">Register your business</a></p>
   {:else if mode==='register'}
    <div><h2 class="text-2xl font-semibold tracking-tight">Register your business</h2><p class="label mt-1 text-sm">Step {step} of 3 · {['Business details','Owner account','Verify email'][step-1]}</p>
     <div class="mt-3 grid grid-cols-3 gap-1.5" aria-hidden="true">{#each [1,2,3] as s}<span class={['h-1 rounded-full',s<=step?'bg-black':'bg-muted']}></span>{/each}</div></div>
    <form class="grid gap-4" onsubmit={next}>
     {#if step===1}
      <label class="grid gap-1.5"><span class="label">Business name</span><Input bind:value={biz.company} oninput={title} required minlength={2} maxlength={100} autocomplete="organization"/></label>
      <div class="grid gap-4 sm:grid-cols-2">
       <label class="grid gap-1.5"><span class="label">Company ID (for sign-in links)</span><Input bind:value={biz.slug} oninput={()=>slugEdited=true} required pattern={patterns.slug} minlength={3} maxlength={50} autocapitalize="none" placeholder="annex-jewellers"/></label>
       <label class="grid gap-1.5"><span class="label">Business type</span><select class="select" bind:value={biz.businessType}>{#each businessTypes as t}<option>{t}</option>{/each}</select></label>
       <label class="grid gap-1.5"><span class="label">Business phone</span><Input bind:value={biz.phone} type="tel" required pattern={patterns.phone} autocomplete="tel" placeholder="+91 98765 43210"/></label>
       <label class="grid gap-1.5"><span class="label">GSTIN (optional)</span><Input bind:value={biz.gstin} oninput={upper} pattern={patterns.gstin} maxlength={15} placeholder="24ABCDE1234F1Z5"/></label>
       <label class="grid gap-1.5"><span class="label">PAN (optional)</span><Input bind:value={biz.pan} oninput={upper} pattern={patterns.pan} maxlength={10} placeholder="ABCDE1234F"/></label>
       <label class="grid gap-1.5"><span class="label">PIN code</span><Input bind:value={biz.pincode} required pattern={patterns.pincode} inputmode="numeric" maxlength={6} autocomplete="postal-code"/></label>
      </div>
      <label class="grid gap-1.5"><span class="label">Address</span><Input bind:value={biz.address} required minlength={5} maxlength={500} autocomplete="street-address"/></label>
      <div class="grid gap-4 sm:grid-cols-2">
       <label class="grid gap-1.5"><span class="label">City</span><Input bind:value={biz.city} oninput={title} required minlength={2} maxlength={80} autocomplete="address-level2"/></label>
       <label class="grid gap-1.5"><span class="label">State</span><Input bind:value={biz.state} oninput={title} list="states" required minlength={2} maxlength={80} autocomplete="address-level1"/><datalist id="states">{#each states as s}<option value={s}></option>{/each}</datalist></label>
      </div>
     {:else if step===2}
      <label class="grid gap-1.5"><span class="label">Your full name</span><Input bind:value={biz.name} oninput={title} required minlength={2} maxlength={100} autocomplete="name" autofocus/></label>
      <label class="grid gap-1.5"><span class="label">Email (we send a code to verify it)</span><Input bind:value={biz.email} type="email" required maxlength={254} autocomplete="email"/></label>
      <label class="grid gap-1.5"><span class="label">Password (12–72 characters)</span><Input bind:value={biz.password} type="password" required minlength={12} maxlength={72} autocomplete="new-password"/></label>
      <label class="grid gap-1.5"><span class="label">Confirm password</span><Input bind:value={biz.confirm} type="password" required minlength={12} maxlength={72} autocomplete="new-password"/></label>
     {:else}
      <div class="flex gap-3 rounded-md border p-3"><MailCheck class="size-5 shrink-0"/><p>{notice||`Enter the 6-digit code we emailed to ${biz.email}.`}</p></div>
      <label class="grid gap-1.5"><span class="label">Verification code</span><Input bind:value={biz.otp} required pattern={patterns.otp} inputmode="numeric" maxlength={6} autocomplete="one-time-code" autofocus class="text-center text-lg tracking-[0.5em]"/></label>
      <button type="button" class="label justify-self-start underline underline-offset-2" disabled={busy} onclick={()=>sendCode('register',biz.email)}>Send a new code</button>
     {/if}
     {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
     <div class="flex gap-2">{#if step>1}<Button type="button" variant="outline" size="lg" onclick={()=>{step--;error=''}}><ArrowLeft data-icon="inline-start"/>Back</Button>{/if}<Button type="submit" size="lg" class="flex-1" disabled={busy}>{busy?'Please wait…':step===1?'Continue':step===2?'Email me a code':'Create company'}{#if !busy}<ArrowRight data-icon="inline-end"/>{/if}</Button></div>
    </form>
    <p class="label text-sm">Already registered? <a href="/login" class="font-medium text-black underline underline-offset-2">Sign in</a></p>
   {:else}
    <div><h2 class="text-2xl font-semibold tracking-tight">Reset your password</h2><p class="label mt-1 text-sm">{codeSent?'Enter the code from the email and choose a new password.':'We email a 6-digit code to your account email.'}</p></div>
    <form class="grid gap-4" onsubmit={forgot}>
     <label class="grid gap-1.5"><span class="label">Email</span><Input bind:value={reset.email} type="email" required maxlength={254} autocomplete="username" readonly={codeSent}/></label>
     {#if codeSent}
      {#if notice}<div class="flex gap-3 rounded-md border p-3"><MailCheck class="size-5 shrink-0"/><p>{notice}</p></div>{/if}
      <label class="grid gap-1.5"><span class="label">Verification code</span><Input bind:value={reset.otp} required pattern={patterns.otp} inputmode="numeric" maxlength={6} autocomplete="one-time-code" class="text-center text-lg tracking-[0.5em]"/></label>
      <label class="grid gap-1.5"><span class="label">Company ID (only if this email is in more than one company)</span><Input bind:value={reset.slug} pattern={patterns.slug} maxlength={50} autocapitalize="none"/></label>
      <label class="grid gap-1.5"><span class="label">New password (12–72 characters)</span><Input bind:value={reset.password} type="password" required minlength={12} maxlength={72} autocomplete="new-password"/></label>
      <label class="grid gap-1.5"><span class="label">Confirm new password</span><Input bind:value={reset.confirm} type="password" required minlength={12} maxlength={72} autocomplete="new-password"/></label>
     {/if}
     {#if error}<p class="text-destructive" role="alert">{error}</p>{/if}
     <Button type="submit" size="lg" disabled={busy}>{busy?'Please wait…':codeSent?'Change password':'Email me a code'}</Button>
     {#if codeSent}<button type="button" class="label justify-self-start underline underline-offset-2" disabled={busy} onclick={()=>sendCode('reset',reset.email)}>Send a new code</button>{/if}
    </form>
    <p class="label text-sm"><a href="/login" class="font-medium text-black underline underline-offset-2">Back to sign in</a></p>
   {/if}
  </div>
 </main>
</div>
