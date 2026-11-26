<script lang="ts">
 import { onMount } from 'svelte';
 import { Search, Users } from '@lucide/svelte';
 import { Badge } from '$lib/components/ui/badge';
 import { Input } from '$lib/components/ui/input';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import * as Empty from '$lib/components/ui/empty';
 import * as Table from '$lib/components/ui/table';
 import { api } from '$lib/api';
 import { whenLabel, type Link } from '$lib/types';
 // The shop accounts buyers made on a shop's site. Each shop keeps them in its own database on the server (the API's shopdb.go);
 // In your books: the account's first accepted order made or picked its customer, so its later orders carry that customer.
 type Shopper = { id: string; name: string; phone: string; email: string; city: string; inBooks: boolean; createdAt: string; lastAt?: string };
 let {link}:{link:Link}=$props();
 let list=$state<Shopper[]>([]);let total=$state(0);let loading=$state(true);let error=$state('');let find=$state('');
 onMount(()=>{api<{data:Shopper[];total:number}>(`/links/${link.id}/customers`).then(r=>{list=r.data??[];total=r.total}).catch(e=>error=(e as Error).message).finally(()=>loading=false)});
 let shown=$derived(find.trim()?list.filter(s=>[s.name,s.phone,s.email,s.city].join(' ').toLowerCase().includes(find.trim().toLowerCase())):list);
</script>

{#if loading}<div class="grid gap-2">{#each [0,1,2] as i (i)}<Skeleton class="h-10 w-full"/>{/each}</div>
{:else if error}<p class="text-destructive" role="alert">{error}</p>
{:else if !list.length}<Empty.Root class="border"><Empty.Header><Empty.Media variant="icon"><Users/></Empty.Media><Empty.Title>No shop accounts yet</Empty.Title><Empty.Description>Buyers who sign up on this shop's site show here.</Empty.Description></Empty.Header></Empty.Root>
{:else}
 <div class="grid gap-3">
  <div class="flex items-center gap-3"><div class="relative flex-1"><Search class="text-muted-foreground absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="pl-8" bind:value={find} placeholder="Search name, phone, email or city"/></div><span class="label shrink-0">{total} account{total===1?'':'s'}</span></div>
  <div class="overflow-x-auto rounded-lg border"><Table.Root>
   <Table.Header><Table.Row><Table.Head>Name</Table.Head><Table.Head>Phone</Table.Head><Table.Head class="max-sm:hidden">Email</Table.Head><Table.Head>Joined</Table.Head><Table.Head class="max-sm:hidden">Last signed in</Table.Head></Table.Row></Table.Header>
   <Table.Body>{#each shown as s (s.id)}<Table.Row>
    <Table.Cell><div class="font-medium" translate="no">{s.name}</div><div class="flex items-center gap-1.5">{#if s.city}<span class="label" translate="no">{s.city}</span>{/if}{#if s.inBooks}<Badge variant="secondary">In your books</Badge>{/if}</div></Table.Cell>
    <Table.Cell class="whitespace-nowrap" translate="no">{s.phone}</Table.Cell>
    <Table.Cell class="max-sm:hidden" translate="no">{s.email||'—'}</Table.Cell>
    <Table.Cell class="whitespace-nowrap">{whenLabel(s.createdAt)}</Table.Cell>
    <Table.Cell class="whitespace-nowrap max-sm:hidden">{s.lastAt?whenLabel(s.lastAt):'—'}</Table.Cell>
   </Table.Row>{:else}<Table.Row><Table.Cell colspan={5} class="label py-6 text-center">No account matches.</Table.Cell></Table.Row>{/each}</Table.Body>
  </Table.Root></div>
 </div>
{/if}
