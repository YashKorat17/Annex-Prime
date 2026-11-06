<script lang="ts">
 import { X, Check, Building2, ChevronsUpDown, Plus, Settings, LogOut } from '@lucide/svelte';
 import { cn } from '$lib/utils';
 import { route } from '$lib/router.svelte';
 import { menu, apps, moreApps } from '$lib/menu';
 import { maxFirms, type Company, type Firm, type User } from '$lib/types';
 // firms: the companies an owner's account runs (empty for team members); the company at the top switches between them. logout signs out.
 let {user, company, firms, choose, collapsed, open, close, logout}:{user:User;company:Company;firms:Firm[];choose:(id:string)=>void;collapsed:boolean;open:boolean;close:()=>void;logout:()=>void}=$props();
 let sections=$derived(menu(user));
 let appLinks=$derived(apps(user).flatMap(s=>s.items.map(i=>i.href)));
 const under=(href:string)=>route.path===href||route.path.startsWith(href+'/');
 // More apps stays marked on the pages it opens.
 const active=(href:string)=>href==='/'?route.path==='/':href===moreApps.href?under(href)||appLinks.some(under):under(href);
 const initials=(s:string)=>s.split(/\s+/).map(w=>w[0]).join('').slice(0,2).toUpperCase();
 let picker=$state<HTMLDetailsElement>();
 const shut=()=>{if(picker)picker.open=false};
 function pick(id:string){shut();if(id!==company.id){close();choose(id)}}
</script>
{#snippet card()}
 <span class="grid size-8 shrink-0 place-items-center rounded bg-black text-xs font-semibold text-white">{initials(company.name)||'AP'}</span>
 <span class={cn('min-w-0 flex-1',collapsed&&'md:hidden')}><span class="block truncate font-medium">{company.name}</span><span class="label block truncate">{company.businessType||'Business'} · {company.slug}</span></span>
{/snippet}
{#if open}<button class="no-print fixed inset-0 z-30 bg-black/30 md:hidden" aria-label="Close menu" onclick={close}></button>{/if}
<aside class={cn('no-print fixed inset-y-0 left-0 z-40 flex flex-col border-r bg-white transition-[transform,width] duration-200 md:translate-x-0',collapsed?'md:w-16':'md:w-64','w-64',open?'translate-x-0':'-translate-x-full')} aria-label="Sidebar">
 <div class="flex h-14 shrink-0 items-center gap-2.5 border-b px-4">
  <img src="/brand.svg" alt="" class="size-7 shrink-0"/>
  <span class={cn('text-base font-semibold tracking-tight',collapsed&&'md:hidden')}>AnnexPrime</span>
  <button class="ml-auto rounded-md p-1 hover:bg-muted md:hidden" aria-label="Close menu" onclick={close}><X class="size-4"/></button>
 </div>
 {#if user.role==='owner'&&firms.length}
  <!-- An owner switches company here; Settings → Companies registers another. -->
  <details bind:this={picker} class={cn('relative mx-3 mt-3',collapsed&&'md:mx-2')} onfocusout={e=>{const d=e.currentTarget;if(!d.contains(e.relatedTarget as Node))d.open=false}}>
   <summary class={cn('flex cursor-pointer list-none items-center gap-2.5 rounded-md border px-2.5 py-2 hover:bg-muted [&::-webkit-details-marker]:hidden',collapsed&&'md:justify-center md:px-0')} title={`${company.name} · switch company`} aria-label={`Company: ${company.name}. Switch company`}>{@render card()}<ChevronsUpDown class={cn('text-muted-foreground size-4 shrink-0',collapsed&&'md:hidden')}/></summary>
   <div class="absolute left-0 z-50 mt-1 w-60 rounded-md border bg-white p-1 shadow-lg" role="group" aria-label="Companies">
    <div class="label px-2.5 py-1">Companies · {firms.length} of {maxFirms}</div>
    {#each firms as f (f.id)}<button type="button" class="flex w-full items-center gap-2 rounded px-2.5 py-1.5 text-left hover:bg-muted" aria-current={f.id===company.id} onclick={()=>pick(f.id)}>{#if f.id===company.id}<Check class="size-4 shrink-0"/>{:else}<Building2 class="text-muted-foreground size-4 shrink-0"/>{/if}<span class="min-w-0 flex-1"><span class="block truncate">{f.name}</span><span class="label block truncate">{f.gstin||'No GSTIN'}{f.main?' · registered first':''}</span></span></button>{/each}
    <div class="mt-1 border-t pt-1">
     {#if firms.length<maxFirms}<a href="/settings?tab=companies" onclick={()=>{shut();close()}} class="flex items-center gap-2 rounded px-2.5 py-1.5 hover:bg-muted"><Plus class="size-4 shrink-0"/>Register another company</a>{/if}
     <a href="/settings" onclick={()=>{shut();close()}} class="flex items-center gap-2 rounded px-2.5 py-1.5 hover:bg-muted"><Settings class="size-4 shrink-0"/>Company settings</a>
    </div>
   </div>
  </details>
 {:else}
  <a href="/settings" onclick={close} class={cn('mx-3 mt-3 flex items-center gap-2.5 rounded-md border px-2.5 py-2 hover:bg-muted',collapsed&&'md:mx-2 md:justify-center md:px-0')} title={company.name}>{@render card()}</a>
 {/if}
 <nav class="flex-1 overflow-y-auto px-3 py-2" aria-label="Main">
  {#each sections as s}
   {#if s.title}<div class={cn('label mt-4 mb-1 px-2.5 font-medium tracking-wide uppercase',collapsed&&'md:hidden')}>{s.title}</div>{#if collapsed}<div class="my-2 hidden border-t md:block"></div>{/if}{/if}
   {#each s.items as item}<a href={item.href} onclick={close} title={collapsed?item.label:undefined} aria-current={active(item.href)?'page':undefined} class={cn('flex items-center gap-2.5 rounded-md px-2.5 py-2 hover:bg-muted',active(item.href)&&'bg-black text-white hover:bg-black',collapsed&&'md:justify-center md:px-0')}><item.icon class="size-4 shrink-0"/><span class={cn(collapsed&&'md:hidden')}>{item.label}</span></a>{/each}
  {/each}
 </nav>
 <div class={cn('grid gap-1 border-t px-3 py-3',collapsed&&'md:px-2')}>
  <div class={cn('flex items-center gap-2.5 px-1',collapsed&&'md:justify-center md:px-0')}>
   <span class="grid size-8 shrink-0 place-items-center rounded-full bg-muted text-xs font-semibold">{initials(user.name)}</span>
   <span class={cn('min-w-0',collapsed&&'md:hidden')}><span class="block truncate font-medium">{user.name}</span><span class="label block capitalize">{user.role}{user.root?' · root':''}</span></span>
  </div>
  <button type="button" onclick={()=>{close();logout()}} title={collapsed?'Log out':undefined} aria-label="Log out" class={cn('flex items-center gap-2.5 rounded-md px-2.5 py-2 text-left hover:bg-muted',collapsed&&'md:justify-center md:px-0')}><LogOut class="size-4 shrink-0"/><span class={cn(collapsed&&'md:hidden')}>Log out</span></button>
 </div>
</aside>
