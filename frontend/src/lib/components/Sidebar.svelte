<script lang="ts">
 import { chatUnread } from '$lib/chat.svelte';
 import { X, Check, Building2, ChevronsUpDown, Plus, Settings, LogOut, LockKeyhole, KeyRound } from '@lucide/svelte';
 import { cn } from '$lib/utils';
 import { route } from '$lib/router.svelte';
 import { menu, apps, moreApps } from '$lib/menu';
 import { maxFirms, type Company, type Firm, type User } from '$lib/types';
 import { outside, closeOnTabOut } from '$lib/outside';
 import { appVersion } from '$lib/api';
 import LanguageSwitch from './LanguageSwitch.svelte';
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
 <span class="grid size-8 shrink-0 place-items-center rounded-lg bg-gradient-to-br from-zinc-700 to-zinc-950 text-xs font-semibold text-white shadow-sm">{initials(company.name)||'AO'}</span>
 <span class={cn('min-w-0 flex-1',collapsed&&'lg:hidden')}><span class="block truncate font-medium">{company.name}</span><span class="label block truncate">{company.businessType||'Business'} · {company.slug}</span></span>
{/snippet}
<svelte:window onkeydown={e=>{if(open&&e.key==='Escape')close()}}/>
<!-- Phones and tablets (below lg): a drawer over the page, opened from the header or the tab bar's Menu. -->
{#if open}<button class="no-print fixed inset-0 z-30 bg-black/30 lg:hidden" aria-label="Close menu" onclick={close}></button>{/if}
<aside class={cn('no-print fixed inset-y-0 left-0 z-40 flex flex-col border-r bg-white transition-[transform,width] duration-200 lg:translate-x-0',collapsed?'lg:w-16':'lg:w-64','w-72 max-w-[85vw] pt-(--safe-top) pb-(--safe-bottom) pl-[env(safe-area-inset-left)] lg:pt-(--titlebar-h) lg:pb-0 lg:pl-0',open?'translate-x-0 shadow-xl lg:shadow-none':'-translate-x-full')} aria-label="Sidebar">
 <div class="flex h-14 shrink-0 items-center gap-2.5 border-b px-4">
  <img src="/brand.svg" alt="" class="size-7 shrink-0 drop-shadow-sm"/>
  <span class={cn('text-[15px] font-semibold tracking-tight',collapsed&&'lg:hidden')}>AnnexOne</span><span class={cn('label tabular-nums',collapsed&&'lg:hidden')} title="Version">v{appVersion}</span>
  <button class="ml-auto grid size-9 place-items-center rounded-md hover:bg-muted active:bg-muted lg:hidden" aria-label="Close menu" onclick={close}><X class="size-5"/></button>
 </div>
 {#if user.role==='owner'&&firms.length}
  <!-- An owner switches company here; Settings → Companies registers another. It closes on a press outside, not on focusout: iOS
       Safari does not focus a tapped button, so closing on focusout hid the list before the tap on a company landed. In the phone
       drawer the list opens in place, below the card; on wide screens it floats over the menu. -->
  <details bind:this={picker} class={cn('relative mx-3 mt-3',collapsed&&'lg:mx-2')} use:outside={shut} onfocusout={closeOnTabOut}>
   <summary class={cn('flex cursor-pointer list-none items-center gap-2.5 rounded-xl border bg-white px-2.5 py-2 shadow-(--shadow-card) transition hover:bg-zinc-50 [&::-webkit-details-marker]:hidden',collapsed&&'lg:justify-center lg:px-0')} title={`${company.name} · switch company`} aria-label={`Company: ${company.name}. Switch company`}>{@render card()}<ChevronsUpDown class={cn('text-muted-foreground size-4 shrink-0',collapsed&&'lg:hidden')}/></summary>
   <div class="mt-1 rounded-xl border bg-white p-1 shadow-sm lg:absolute lg:left-0 lg:z-50 lg:w-60 lg:shadow-(--shadow-float)" role="group" aria-label="Companies">
    <div class="label px-2.5 py-1">Companies · {firms.length} of {maxFirms}</div>
    {#each firms as f (f.id)}<button type="button" class="flex w-full touch-manipulation items-center gap-2 rounded px-2.5 py-1.5 text-left hover:bg-muted active:bg-muted pointer-coarse:py-2.5" aria-current={f.id===company.id} onclick={()=>pick(f.id)}>{#if f.id===company.id}<Check class="size-4 shrink-0"/>{:else}<Building2 class="text-muted-foreground size-4 shrink-0"/>{/if}<span class="min-w-0 flex-1"><span class="block truncate">{f.name}</span><span class="label block truncate">{f.id!==company.id&&!f.pin&&!f.main?'Not on this device':`${f.gstin||'No GSTIN'}${f.main?' · registered first':''}`}</span></span>{#if f.id!==company.id}{#if f.pin}<KeyRound class="text-muted-foreground size-3.5 shrink-0" aria-label="Asks for its M-Pin"/>{:else}<LockKeyhole class="text-muted-foreground size-3.5 shrink-0" aria-label={f.main?'Asks for your password':'Add it to this device first'}/>{/if}{/if}</button>{/each}
    <div class="mt-1 border-t pt-1">
     {#if firms.length<maxFirms}<a href="/settings?tab=companies" onclick={()=>{shut();close()}} class="flex items-center gap-2 rounded px-2.5 py-1.5 hover:bg-muted pointer-coarse:py-2.5"><Plus class="size-4 shrink-0"/>Register another company</a>{/if}
     <a href="/settings?tab=business" onclick={()=>{shut();close()}} class="flex items-center gap-2 rounded px-2.5 py-1.5 hover:bg-muted pointer-coarse:py-2.5"><Settings class="size-4 shrink-0"/>Company settings</a>
    </div>
   </div>
  </details>
 {:else}
  <a href="/settings?tab=business" onclick={close} class={cn('mx-3 mt-3 flex items-center gap-2.5 rounded-xl border bg-white px-2.5 py-2 shadow-(--shadow-card) transition hover:bg-zinc-50',collapsed&&'lg:mx-2 lg:justify-center lg:px-0')} title={company.name}>{@render card()}</a>
 {/if}
 <nav class="flex-1 overflow-y-auto overscroll-contain px-3 py-2" aria-label="Main">
  {#each sections as s}
   {#if s.title}<div class={cn('mt-5 mb-1.5 px-2.5 text-[10.5px] font-semibold tracking-[0.09em] text-zinc-400 uppercase',collapsed&&'lg:hidden')}>{s.title}</div>{#if collapsed}<div class="my-2 hidden border-t lg:block"></div>{/if}{/if}
   {#each s.items as item}<a href={item.href} onclick={close} title={collapsed?item.label:undefined} aria-current={active(item.href)?'page':undefined} class={cn('group/nav flex items-center gap-2.5 rounded-lg px-2.5 py-[7px] text-[13.5px] font-medium text-zinc-600 transition-colors hover:bg-zinc-100 hover:text-zinc-950 pointer-coarse:py-2.5 pointer-coarse:text-[15px]',active(item.href)&&'bg-zinc-950 text-white shadow-sm shadow-zinc-950/25 hover:bg-zinc-950 hover:text-white',collapsed&&'lg:justify-center lg:px-0')}><item.icon class={cn('size-4 shrink-0 transition-colors',active(item.href)?'text-white':'text-zinc-400 group-hover/nav:text-zinc-700')}/><span class={cn('flex-1',collapsed&&'lg:hidden')}>{item.label}</span>{#if item.href==='/chat'&&chatUnread.chats}<span class={cn('grid min-w-5 place-items-center rounded-full bg-red-600 px-1.5 text-xs font-semibold text-white',collapsed&&'lg:hidden')} aria-label={`${chatUnread.chats} unread`}>{chatUnread.chats}</span>{/if}</a>{/each}
  {/each}
 </nav>
 <!-- Who is signed in, in one row: their initials and name (opening Your account) and a Log out button at the end. A collapsed
      sidebar stacks the two. -->
 <div class={cn('shrink-0 border-t p-3',collapsed&&'lg:px-2')}>
  <div class={cn('flex items-center gap-1 rounded-xl border bg-zinc-50/80 p-1.5',collapsed&&'lg:flex-col lg:border-0 lg:bg-transparent lg:p-0')}>
   <a href="/settings?tab=account" onclick={close} title={`${user.name} · your account`} class={cn('flex min-w-0 flex-1 items-center gap-2.5 rounded-md p-1 hover:bg-white',collapsed&&'lg:flex-none lg:p-0')}>
    <span class="grid size-8 shrink-0 place-items-center rounded-full bg-gradient-to-br from-zinc-700 to-zinc-950 text-xs font-semibold text-white ring-2 ring-white">{initials(user.name)||'?'}</span>
    <span class={cn('min-w-0 leading-tight',collapsed&&'lg:hidden')}><span class="block truncate text-sm font-medium" translate="no">{user.name}</span><span class="label block truncate capitalize">{user.role}{user.root?' · root':''}</span></span>
   </a>
   <LanguageSwitch class="size-9 justify-center px-0 hover:bg-white pointer-coarse:size-11"/>
   <button type="button" onclick={()=>{close();logout()}} title="Log out" aria-label="Log out" class="grid size-9 shrink-0 touch-manipulation place-items-center rounded-md text-muted-foreground hover:bg-white hover:text-destructive active:bg-white pointer-coarse:size-11"><LogOut class="size-4"/></button>
  </div>
 </div>
</aside>
