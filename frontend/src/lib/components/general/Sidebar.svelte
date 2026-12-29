<script lang="ts">

 import { X, Check, Building2, ChevronsUpDown, Plus, Settings, LogOut, LockKeyhole, KeyRound } from '@lucide/svelte';
 import { cn } from '$lib/utils';
 import { route } from '$lib/router.svelte';
 import { menu, apps, moreApps } from '$lib/menu';
 import { maxFirms, roleLabel, type Company, type Firm, type User } from '$lib/types';
 import { outside, closeOnTabOut } from '$lib/outside';
 import { slideMark } from '$lib/slidemark';
 import { appVersion } from '$lib/api';
 import LanguageSwitch from './LanguageSwitch.svelte';
 import ThemeSwitch from './ThemeSwitch.svelte';
 // firms: the companies an owner's account runs (empty for team members); the company at the top switches between them. Every switch
 // asks for the M-Pin the company has on this device (the registered one also takes the password); one not on this device says so.
 // logout signs out.
 let {user, company, firms, choose, collapsed, open, close, logout}:{user:User;company:Company;firms:Firm[];choose:(id:string)=>void;collapsed:boolean;open:boolean;close:()=>void;logout:()=>void}=$props();
 let sections=$derived(menu(user));
 let appLinks=$derived((apps(user)??[]).flatMap(s=>(s?.items??[]).map(i=>i.href)));
 const under=(href:string)=>route.path===href||route.path.startsWith(href+'/');
 // More apps stays marked on the pages it opens.
 const active=(href:string)=>href==='/'?route.path==='/':href===moreApps.href?under(href)||appLinks.some(under):under(href);
 const initials=(s:string)=>s.split(/\s+/).map(w=>w[0]).join('').slice(0,2).toUpperCase();
 let picker=$state<HTMLDetailsElement>();
 const shut=()=>{if(picker)picker.open=false};
 function pick(id:string){shut();if(id!==company.id){close();choose(id)}}
</script>
{#snippet card()}
 <span class="grid size-8 shrink-0 place-items-center rounded-lg bg-foreground text-xs font-semibold text-background">{initials(company.name)||'AO'}</span>
 <span class={cn('min-w-0 flex-1',collapsed&&'lg:hidden')}><span class="block truncate font-medium">{company.name}</span><span class="label block truncate">{company.businessType||'Business'} · {company.slug}</span></span>
{/snippet}
<svelte:window onkeydown={e=>{if(open&&e.key==='Escape')close()}}/>
<!-- Phones and tablets (below lg): a drawer over the page, opened from the header or the tab bar's Menu. -->
{#if open}<button class="come no-print fixed inset-0 z-30 bg-black/30 lg:hidden" aria-label="Close menu" onclick={close}></button>{/if}
<aside class={cn('no-print fixed inset-y-0 left-0 z-40 flex flex-col border-r bg-white transition-[translate,transform,width] duration-300 ease-(--ease-sheet) lg:translate-x-0',collapsed?'lg:w-16':'lg:w-64','w-72 max-w-[85vw] pt-(--safe-top) pb-(--safe-bottom) pl-[env(safe-area-inset-left)] lg:pt-(--titlebar-h) lg:pb-0 lg:pl-0',open?'translate-x-0 shadow-xl lg:shadow-none':'-translate-x-full')} aria-label="Sidebar">
 <div class="flex h-14 shrink-0 items-center gap-2.5 border-b px-4">
  <img src="/brand.svg" alt="" class="size-7 shrink-0"/>
  <span class={cn('text-base font-semibold',collapsed&&'lg:hidden')}>AnnexOne</span><span class={cn('label tabular-nums',collapsed&&'lg:hidden')} title="Version">v{appVersion}</span>
  <button class="ml-auto grid size-9 place-items-center rounded-full hover:bg-muted active:bg-muted lg:hidden" aria-label="Close menu" onclick={close}><X class="size-5"/></button>
 </div>
 {#if user.role==='owner'&&firms.length}
  <!-- An owner switches company here; Settings → Companies registers another. It closes on a press outside, not on focusout: iOS
       Safari does not focus a tapped button, so closing on focusout hid the list before the tap on a company landed. In the phone
       drawer the list opens in place, below the card; on wide screens it floats over the menu. -->
  <details bind:this={picker} class={cn('relative mx-3 mt-3',collapsed&&'lg:mx-2')} {@attach outside(shut)} onfocusout={closeOnTabOut}>
   <summary class={cn('flex cursor-pointer list-none items-center gap-2.5 rounded-2xl bg-muted px-2.5 py-2 transition-colors hover:bg-accent [&::-webkit-details-marker]:hidden',collapsed&&'lg:justify-center lg:px-0')} title={`${company.name} · switch company`} aria-label={`Company: ${company.name}. Switch company`}>{@render card()}<ChevronsUpDown class={cn('text-muted-foreground size-4 shrink-0',collapsed&&'lg:hidden')}/></summary>
   <div class="drop mt-1 origin-top rounded-2xl border bg-white p-1.5 shadow-sm lg:absolute lg:left-0 lg:z-50 lg:w-60 lg:shadow-xl" role="group" aria-label="Companies">
    <div class="label px-2.5 py-1">Companies · {firms.length} of {maxFirms}</div>
    {#each firms as f (f.id)}<button type="button" class="flex w-full touch-manipulation items-center gap-2 rounded-xl px-2.5 py-1.5 text-left hover:bg-accent active:bg-accent pointer-coarse:py-2.5" aria-current={f.id===company.id} onclick={()=>pick(f.id)}>{#if f.id===company.id}<Check class="size-4 shrink-0"/>{:else}<Building2 class="text-muted-foreground size-4 shrink-0"/>{/if}<span class="min-w-0 flex-1"><span class="block truncate">{f.name}</span><span class="label block truncate">{f.id!==company.id&&!f.pin&&!f.main?'Not on this device':`${f.gstin||'No GSTIN'}${f.main?' · registered first':''}`}</span></span>{#if f.id!==company.id}{#if f.pin}<KeyRound class="text-muted-foreground size-3.5 shrink-0" aria-label="Asks for its M-Pin"/>{:else}<LockKeyhole class="text-muted-foreground size-3.5 shrink-0" aria-label={f.main?'Asks for your password':'Add it to this device first'}/>{/if}{/if}</button>{/each}
    <div class="mt-1 border-t pt-1">
     {#if firms.length<maxFirms}<a href="/settings?tab=companies" onclick={()=>{shut();close()}} class="flex items-center gap-2 rounded-xl px-2.5 py-1.5 hover:bg-accent pointer-coarse:py-2.5"><Plus class="size-4 shrink-0"/>Register another company</a>{/if}
     <a href="/settings?tab=business" onclick={()=>{shut();close()}} class="flex items-center gap-2 rounded-xl px-2.5 py-1.5 hover:bg-accent pointer-coarse:py-2.5"><Settings class="size-4 shrink-0"/>Company settings</a>
    </div>
   </div>
  </details>
 {:else}
  <a href="/settings?tab=business" onclick={close} class={cn('mx-3 mt-3 flex items-center gap-2.5 rounded-2xl bg-muted px-2.5 py-2 transition-colors hover:bg-accent',collapsed&&'lg:mx-2 lg:justify-center lg:px-0')} title={company.name}>{@render card()}</a>
 {/if}
 <!-- The mark behind the page that is open slides to the one opened next. -->
 <nav class="mark-list relative flex-1 overflow-y-auto overscroll-contain px-3 py-2 [--mark-radius:0.75rem]" aria-label="Main" {@attach slideMark}>
  {#each sections as s}
   {#if s.title}<div class={cn('label mt-4 mb-1 px-2.5 font-medium tracking-wide uppercase',collapsed&&'lg:hidden')}>{s.title}</div>{#if collapsed}<div class="my-2 hidden border-t lg:block"></div>{/if}{/if}
   {#each s.items as item}<a href={item.href} onclick={close} title={collapsed?item.label:undefined} aria-current={active(item.href)?'page':undefined} class={cn('group/item flex items-center gap-2.5 rounded-xl px-2.5 py-2 transition-colors pointer-coarse:py-2.5 pointer-coarse:text-[15px]',active(item.href)?'font-medium':'hover:bg-muted',collapsed&&'lg:justify-center lg:px-0')}><item.icon class={cn('size-4 shrink-0 transition-[scale,color] duration-300 ease-(--ease-spring) group-active/item:scale-80',active(item.href)&&'text-primary')}/><span class={cn('flex-1',collapsed&&'lg:hidden')}>{item.label}</span></a>{/each}
  {/each}
 </nav>
 <!-- Who is signed in, in one row: their initials and name (opening Your account) and a Log out button at the end. A collapsed
      sidebar stacks the two. -->
 <div class={cn('shrink-0 border-t p-3',collapsed&&'lg:px-2')}>
  <div class={cn('flex items-center gap-1 rounded-2xl bg-muted p-1.5',collapsed&&'lg:flex-col lg:bg-transparent lg:p-0')}>
   <a href="/settings?tab=account" onclick={close} title={`${user.name} · your account`} class={cn('flex min-w-0 flex-1 items-center gap-2.5 rounded-xl p-1 hover:bg-white',collapsed&&'lg:flex-none lg:p-0')}>
    <span class="grid size-8 shrink-0 place-items-center rounded-full bg-black text-xs font-semibold text-white">{initials(user.name)||'?'}</span>
    <span class={cn('min-w-0 leading-tight',collapsed&&'lg:hidden')}><span class="block truncate text-sm font-medium" translate="no">{user.name}</span><span class="label block truncate capitalize">{roleLabel(user.role)}{user.root?' · root':''}</span></span>
   </a>
   <LanguageSwitch class="size-9 justify-center px-0 hover:bg-white pointer-coarse:size-11"/>
   <ThemeSwitch class="size-9 justify-center px-0 hover:bg-white pointer-coarse:size-11"/>
   <button type="button" onclick={()=>{close();logout()}} title="Log out" aria-label="Log out" class="grid size-9 shrink-0 touch-manipulation place-items-center rounded-full text-muted-foreground hover:bg-white hover:text-destructive active:bg-white pointer-coarse:size-11"><LogOut class="size-4"/></button>
  </div>
 </div>
</aside>
