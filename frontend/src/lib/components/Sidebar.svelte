<script lang="ts">
 import { LayoutDashboard, ScanLine, Users, Gem, Warehouse, ReceiptText, FileText, Wallet, ShoppingBag, ArrowDownLeft, Coins, FolderOpen, ShieldCheck, DatabaseBackup, History, Settings, Store, Network, HardHat, Hammer, HandCoins, Link2, LifeBuoy, X } from '@lucide/svelte';
 import { cn } from '$lib/utils';
 import { route } from '$lib/router.svelte';
 import { canRead, canWrite, type Company, type User } from '$lib/types';
 let {user, company, collapsed, open, close}:{user:User;company:Company;collapsed:boolean;open:boolean;close:()=>void}=$props();
 let admin=$derived(['owner','admin'].includes(user.role));
 type Item={href:string;label:string;icon:typeof Users};
 // Staff do not see what the company spends and pays its people, so those pages and their empty sections stay off the menu.
 const hidden:Record<string,string>={'/employees':'employees','/works':'works','/wages':'wages','/expenses':'expenses'};
 let sections=$derived<{title:string;items:Item[]}[]>([
  {title:'',items:[{href:'/',label:'Overview',icon:LayoutDashboard},{href:'/scanner',label:'Scanner',icon:ScanLine}]},
  {title:'Sales',items:[{href:'/customers',label:'Customers',icon:Users},{href:'/invoices',label:'Invoices',icon:ReceiptText},{href:'/invoices/new?retail',label:'Retail invoice',icon:Store},{href:'/estimates',label:'Estimates',icon:FileText},{href:'/orders',label:'Orders',icon:ShoppingBag},{href:'/payments',label:'Payments',icon:Wallet}]},
  {title:'Inventory',items:[{href:'/products',label:'Products',icon:Gem},{href:'/racks',label:'Racks',icon:Warehouse},{href:'/metal-stock',label:'Metal stock',icon:Coins}]},
  {title:'Work',items:[{href:'/employees',label:'Employees',icon:HardHat},{href:'/works',label:'Works',icon:Hammer},{href:'/wages',label:'Work payments',icon:HandCoins}]},
  {title:'Finance',items:[{href:'/expenses',label:'Expenses',icon:ArrowDownLeft}]},
  {title:'Annex Ecosystem',items:[{href:'/aes',label:'AES invoices',icon:Network}]},
  {title:'Online',items:[...(canWrite(user.role,'links')||canWrite(user.role,'orders')?[{href:'/links',label:'Links',icon:Link2}]:[]),...(canWrite(user.role,'customers')?[{href:'/care',label:'Customer care',icon:LifeBuoy}]:[])]},
  {title:'Workspace',items:[{href:'/files',label:'Files',icon:FolderOpen},...(admin?[{href:'/team',label:'Team',icon:ShieldCheck},{href:'/backups',label:'Backups',icon:DatabaseBackup},{href:'/activity',label:'Activity log',icon:History}]:[]),{href:'/settings',label:'Settings',icon:Settings}]},
 ].map(s=>({...s,items:s.items.filter(i=>!hidden[i.href]||canRead(user.role,hidden[i.href]))})).filter(s=>s.items.length));
 const active=(href:string)=>href==='/'?route.path==='/':route.path===href||route.path.startsWith(href+'/');
 const initials=(s:string)=>s.split(/\s+/).map(w=>w[0]).join('').slice(0,2).toUpperCase();
</script>
{#if open}<button class="no-print fixed inset-0 z-30 bg-black/30 md:hidden" aria-label="Close menu" onclick={close}></button>{/if}
<aside class={cn('no-print fixed inset-y-0 left-0 z-40 flex flex-col border-r bg-white transition-[transform,width] duration-200 md:translate-x-0',collapsed?'md:w-16':'md:w-64','w-64',open?'translate-x-0':'-translate-x-full')} aria-label="Sidebar">
 <div class="flex h-14 shrink-0 items-center gap-2.5 border-b px-4">
  <img src="/brand.svg" alt="" class="size-7 shrink-0"/>
  <span class={cn('text-base font-semibold tracking-tight',collapsed&&'md:hidden')}>AnnexPrime</span>
  <button class="ml-auto rounded-md p-1 hover:bg-muted md:hidden" aria-label="Close menu" onclick={close}><X class="size-4"/></button>
 </div>
 <a href="/settings" onclick={close} class={cn('mx-3 mt-3 flex items-center gap-2.5 rounded-md border px-2.5 py-2 hover:bg-muted',collapsed&&'md:mx-2 md:justify-center md:px-0')} title={company.name}>
  <span class="grid size-8 shrink-0 place-items-center rounded bg-black text-xs font-semibold text-white">{initials(company.name)||'AP'}</span>
  <span class={cn('min-w-0',collapsed&&'md:hidden')}><span class="block truncate font-medium">{company.name}</span><span class="label block truncate">{company.businessType||'Business'} · {company.slug}</span></span>
 </a>
 <nav class="flex-1 overflow-y-auto px-3 py-2" aria-label="Main">
  {#each sections as s}
   {#if s.title}<div class={cn('label mt-4 mb-1 px-2.5 font-medium tracking-wide uppercase',collapsed&&'md:hidden')}>{s.title}</div>{#if collapsed}<div class="my-2 hidden border-t md:block"></div>{/if}{/if}
   {#each s.items as item}<a href={item.href} onclick={close} title={collapsed?item.label:undefined} aria-current={active(item.href)?'page':undefined} class={cn('flex items-center gap-2.5 rounded-md px-2.5 py-2 hover:bg-muted',active(item.href)&&'bg-black text-white hover:bg-black',collapsed&&'md:justify-center md:px-0')}><item.icon class="size-4 shrink-0"/><span class={cn(collapsed&&'md:hidden')}>{item.label}</span></a>{/each}
  {/each}
 </nav>
 <div class={cn('flex items-center gap-2.5 border-t px-4 py-3',collapsed&&'md:justify-center md:px-0')}>
  <span class="grid size-8 shrink-0 place-items-center rounded-full bg-muted text-xs font-semibold">{initials(user.name)}</span>
  <span class={cn('min-w-0',collapsed&&'md:hidden')}><span class="block truncate font-medium">{user.name}</span><span class="label block capitalize">{user.role}</span></span>
 </div>
</aside>
