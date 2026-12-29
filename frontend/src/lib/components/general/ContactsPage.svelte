<script lang="ts">
 import { onMount, untrack } from 'svelte';
 import type { Attachment } from 'svelte/attachments';
 import { BookUser, Download, Eraser, HardHat, Mail, MapPin, MessageCircle, Pencil, Phone, Plus, Search, Store, Tag, Tags, Trash2, Upload, Users } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as Table from '$lib/components/ui/table';
 import * as Tabs from '$lib/components/ui/tabs';
 import { Button } from '$lib/components/ui/button';
 import { badgeVariants } from '$lib/components/ui/badge';
 import { Input } from '$lib/components/ui/input';
 import { Skeleton } from '$lib/components/ui/skeleton';
 import { Textarea } from '$lib/components/ui/textarea';
 import ContactsChoose from './ContactsChoose.svelte';
 import ContactTagPicker from './ContactTagPicker.svelte';
 import ContactTags from './ContactTags.svelte';
 import PageSkeleton from './PageSkeleton.svelte';
 import StatePicker from './StatePicker.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { api, type Reply } from '$lib/api';
 import { heldFor } from '$lib/held';
 import { validEmail, validPhone, title } from '$lib/validate';
 import { readVcf, writeVcf } from '$lib/vcf';
 import { canRead, type ContactImport, type ContactInput, type ContactRow, type ContactTidy } from '$lib/types';
 import { downloading, saveFile } from '$lib/waiting.svelte';
 import { pageMemory } from '$lib/router.svelte';
 // /contacts (Sales → Contacts, contacts.rs): everyone the company has a number for, in one list: its customers, its employees, the
 // buyers on its retail bills, and the contacts added here (a courier, a hallmarking centre), who are none of those. The first three
 // are read from their own records and changed there; only added contacts are changed here. A role sees the kinds it may read.
 // Anyone in the list can have tags (contact_tags.rs), whoever keeps their record, and is found by them.
 let { store, writable }: { store: WorkspaceStore; writable: boolean } = $props();
 let role = $derived(store.user?.role ?? '');
 onMount(() => { void store.loadContactTags().catch(() => { /* the people come with the tags they have; the windows of the tags say there are none */ }); });

 type Row = ContactRow; type From = Row['from']; type Tab = 'all' | From;
 let tabs = $derived(([['all', 'All'], ['customers', 'Customers'], ['employees', 'Employees'], ['retail', 'Retail buyers'], ['added', 'Added here']] as [Tab, string][]).filter(([t]) => (t !== 'employees' && t !== 'retail') || canRead(role, t)));
 const kindOf: Record<From, { label: string; icon: typeof Users; tone: string }> = {
  customers: { label: 'Customer', icon: Users, tone: 'bg-blue-500/10 text-blue-700' }, employees: { label: 'Employee', icon: HardHat, tone: 'bg-amber-500/15 text-amber-800' },
  retail: { label: 'Retail buyer', icon: Store, tone: 'bg-emerald-500/15 text-emerald-700' }, added: { label: 'Contact', icon: BookUser, tone: 'bg-muted text-foreground' },
 };
 // Come back to, the page stands as it was left, as far down as it was read.
 const memory = pageMemory<{ tab: Tab; q: string }>('contacts'), was = memory.was;
 let tab = $state<Tab>(was?.tab ?? 'all'); let q = $state(was?.q ?? '');
 $effect(() => memory.keep({ tab, q }));

 // The server joins everybody, sorts and searches them (contact_list.rs, v2.13), and gives 15 at a time: the first 15 as the page opens,
 // the next ones as the end of the list comes near. asked is how it read a sentence: "silver wholesalers in Rajkot who give credit".
 const size = 15;
 type Listed = { total: number; counts: Record<Tab, number>; added: number; everyone: number; asked: { used: string[]; not: string[]; unknown: string[]; near: boolean } | null };
 // What is on the page: the people read so far, and what they answer (the tab and the words, as the address asks for them).
 type Shown = { asks: string; rows: Row[]; of: Listed };
 let asks = $derived(new URLSearchParams({ tab, q: q.trim() }).toString());
 // The answers read last stay in memory, so a tab opened again shows its first people at once while they are read again.
 const held = untrack(() => heldFor(store)), kept = (k: string) => held.get<Shown>(`contacts?${k}`), first = (s: Shown): Shown => ({ ...s, rows: s.rows.slice(0, size) });
 let shown = $state.raw<Shown | null>(untrack(() => { const s = kept(asks); return s ? was ? s : first(s) : null; }));
 let rows = $derived(shown?.rows ?? []); let total = $derived(shown?.of.total ?? 0); let asked = $derived(shown?.of.asked);
 // waiting: those on the page answer what was asked before; the new ones are on their way.
 let waiting = $derived(!!shown && shown.asks !== asks);
 let loadError = $state(''); let turn = 0;
 const people = (k: string, from: number, limit = size) => api<Listed & { data: Row[] }>(`/contacts/list?${k}&from=${from}&limit=${limit}`);
 const show = (s: Shown) => { shown = s; loadError = ''; held.set(`contacts?${s.asks}`, s); };
 // read asks for the first people of a tab or a search. When those are on the page already it asks for as many as it shows, so a change
 // made here or by somebody else never takes the list from under the finger; the server gives up to 100 at once.
 async function read(k: string) {
  const n = ++turn, want = shown?.asks === k ? Math.max(size, shown.rows.length) : size, got = new Map<string, Row>();
  try {
   for (let from = 0; ;) {
    const { data, ...of } = await people(k, from, Math.min(100, want - from));
    if (n !== turn) return;
    // When somebody is added between two answers, the last of the one is the first of the other too: each is listed once.
    for (const r of data) got.set(r.who, r);
    from += data.length;
    if (!data.length || from >= Math.min(want, of.total)) return show({ asks: k, rows: [...got.values()], of });
   }
  } catch (e) { if (n === turn) loadError = (e as Error).message; }
 }
 // Read again when the tab or the words change, and after a change of the contacts or the records, here or elsewhere. The first load of
 // the workspace changes nothing on this page, so only what is caught up after it counts. Typing waits a moment for the next letter.
 let caughtUp = $derived(Math.max(1, store.refreshed));
 $effect(() => {
  const k = asks; void caughtUp; void store.changes.contacts; void store.changes.all;
  return untrack(() => {
   const other = !!shown && shown.asks !== k, before = other ? kept(k) : undefined;
   if (before) shown = first(before);
   const t = setTimeout(() => void read(k), other && !before && q.trim() ? 200 : 0);
   return () => clearTimeout(t);
  });
 });
 // The next 15, once the end of the list is near. They wait a moment after the ones before them: by then it is known whether the end is still
 // near, and somebody who scrolls through thousands stays well within what the server takes in a minute.
 let near = $state(false); let fetching = $state(false);
 const end: Attachment<HTMLElement> = node => { const io = new IntersectionObserver(e => { near = e[e.length - 1].isIntersecting; }, { rootMargin: '700px' }); io.observe(node); return () => { io.disconnect(); near = false; }; };
 async function more() {
  const now = shown, n = turn;
  if (!now) return;
  fetching = true;
  try {
   const { data, ...of } = await people(now.asks, now.rows.length);
   // Something else was searched for, or the list was read again meanwhile: these are not the next ones any more.
   if (n !== turn || shown !== now) return;
   const here = new Set(now.rows.map(r => r.who)), next = data.filter(r => !here.has(r.who));
   // Nobody new among them: people came or went before the end of what is shown, so the list is read again as it is now.
   if (!next.length) { await read(now.asks); return; }
   show({ asks: now.asks, rows: [...now.rows, ...next], of });
  } catch (e) { if (n === turn) loadError = (e as Error).message; } finally { fetching = false; }
 }
 $effect(() => { if (!near || fetching || loadError || rows.length >= total) return; const t = setTimeout(() => void more(), 150); return () => clearTimeout(t); });
 const tel = (p: string) => `tel:${p.replace(/[^\d+]/g, '')}`;
 const wa = (p: string) => { const d = p.replace(/\D/g, ''); return `https://wa.me/${d.length === 10 ? '91' + d : d}`; };
 const place = (r: Row) => [r.city, r.state].filter(Boolean).join(', ');

 let formOpen = $state(false); let editing = $state<Row | null>(null); let busy = $state(false); let error = $state('');
 const blank = () => ({ name: '', businessName: '', about: '', phones: '', email: '', address: '', city: '', state: '', notes: '' });
 // The tags chosen on the form, and those chosen for anyone else in the list (tagging).
 let formTags = $state<string[]>([]); let tagging = $state<Row | null>(null); let chosen = $state<string[]>([]); let tagsOpen = $state(false);
 let form = $state(blank());
 const tagIds = (r: Row | null) => (r?.tags ?? []).map(t => t.id);
 function openForm(c?: Row) {
  editing = c ?? null; error = ''; formTags = tagIds(editing);
  form = c ? { name: c.name, businessName: c.businessName, about: c.about, phones: c.phones.join(', '), email: c.email, address: c.address, city: c.city, state: c.state, notes: c.notes } : blank();
  // A number or name just searched for and not found is most likely the one to add.
  if (!c && q.trim() && shown?.asks === asks && !total) { if (/^[\d\s()+-]+$/.test(q.trim())) form.phones = q.trim(); else form.name = q.trim(); }
  formOpen = true;
 }
 const sameTags = (a: string[], b: string[]) => a.length === b.length && a.every(id => b.includes(id));
 async function saveTags() {
  if (!tagging) return;
  busy = true;
  try { toast.success((await store.tagContact(tagging.who, chosen)).message); tagging = null; } catch (e) { toast.error((e as Error).message); } finally { busy = false; }
 }
 const findTag = (name: string) => { q = name; tab = 'all'; };
 async function save(e: SubmitEvent) {
  e.preventDefault(); error = '';
  const phones = form.phones.split(',').map(p => p.trim()).filter(Boolean), wrong = phones.find(p => !validPhone(p)), email = form.email.trim();
  if (form.name.trim().length < 2) { error = 'Enter the contact’s name.'; return; }
  if (wrong) { error = `${wrong} is not a phone number.`; return; }
  if (!phones.length && !email) { error = 'Enter a phone number or an email.'; return; }
  // An address kept from before is saved as it is; only one typed now is checked against the providers AnnexOne takes.
  if (email && email !== (editing?.email ?? '') && !validEmail(email)) { error = 'Enter a valid email address.'; return; }
  const input: ContactInput = { ...form, phones, email };
  busy = true;
  try {
   const before = tagIds(editing), saved = await store.saveContact(input, editing?.id);
   toast.success(saved.message); formOpen = false;
   // The contact is saved by now, so a failure here is about its tags alone.
   if (!sameTags(formTags, before)) await store.tagContact(`added:${saved.data.id}`, formTags).catch(e => toast.error((e as Error).message));
  }
  catch (err) { error = (err as Error).message; } finally { busy = false; }
 }
 // Going out: the people ticked, as a .vcf file a phone, Google or Outlook takes in, which only the root account makes. The server gives
 // everyone with a number or an email, each once, and the file is written here. The list opens with those the page lists ticked, so a
 // search or a tab can be exported as it is, and anybody can be ticked or left out.
 let sending = $state(false); let going = $state.raw(new Set<string>()); let sendable = $state.raw<Row[]>([]);
 let sendList = $derived(sendable.map(r => ({ key: r.who, name: r.name, about: [r.businessName, place(r)].filter(Boolean).join(' · '), phone: r.phones[0] ?? r.email, kind: kindOf[r.from].label, tags: r.tags.map(t => t.name) })));
 async function openSend() {
  busy = true;
  try { sendable = (await api<Reply<Row[]>>(`/contacts/list?${asks}&all=1`)).data; going = new Set(sendable.filter(r => r.on).map(r => r.who)); sending = true; } catch (e) { toast.error((e as Error).message); } finally { busy = false; }
 }
 const send = () => downloading('contacts', async () => {
  const chosenOnes = sendable.filter(r => going.has(r.who));
  if (!chosenOnes.length) return;
  const text = writeVcf(chosenOnes.map(r => ({ name: r.name, business: r.businessName, about: r.from === 'added' ? r.about : '', phones: r.phones, email: r.email, address: r.address, city: r.city, state: r.state, notes: r.notes, tags: r.tags.map(t => t.name) })));
  saveFile(new Blob([text], { type: 'text/vcard;charset=utf-8' }), `${store.company.name.replace(/[^\p{L}\p{N} _-]/gu, '').trim() || 'AnnexOne'} contacts.vcf`, chosenOnes.length === 1 ? '1 contact exported' : `${chosenOnes.length} contacts exported`);
  sending = false;
 });
 // A phone's contacts, from the .vcf file it shares: the file is read here, the server counts what it would bring, and only then,
 // once agreed to, is anything saved. Those not wanted are left out by taking off their tick; the counts are of the whole file.
 let picker = $state<HTMLInputElement>(); let reading = $state(false); let bringing = $state<{ file: string; contacts: ContactInput[]; counts: ContactImport } | null>(null);
 let coming = $state.raw(new Set<string>()); let choosing = $state(false);
 let comingList = $derived(bringing?.contacts.map((c, i) => ({ key: String(i), name: c.name, about: [c.businessName, c.city].filter(Boolean).join(' · '), phone: c.phones?.[0] ?? c.email ?? '' })) ?? []);
 async function pickVcf(e: Event & { currentTarget: HTMLInputElement }) {
  const input = e.currentTarget, file = input.files?.[0];
  if (!file) return;
  reading = true;
  try {
   if (file.size > 100 * 1024 * 1024) throw new Error('This file is too large. Export the contacts without their photos.');
   const { contacts, unusable } = readVcf(await file.text());
   if (!contacts.length) throw new Error(unusable ? 'Nobody in this file has a phone number or an email.' : 'This file has no contacts in it. Choose a .vcf file.');
   const { data } = await store.importContacts(contacts, true);
   coming = new Set(contacts.map((_, i) => String(i))); choosing = false;
   bringing = { file: file.name, contacts, counts: { ...data, skipped: data.skipped + unusable } };
  } catch (err) { toast.error((err as Error).message); } finally { reading = false; input.value = ''; }
 }
 async function bring() {
  const chosenOnes = bringing?.contacts.filter((_, i) => coming.has(String(i))) ?? [];
  if (!chosenOnes.length) return;
  busy = true;
  try { toast.success((await store.importContacts(chosenOnes, false)).message); bringing = null; tab = 'all'; } catch (err) { toast.error((err as Error).message); } finally { busy = false; }
 }
 // Numbers from before, written with +91 or 0, and people in the list twice: counted first, and put right once agreed to.
 let tidying = $state.raw<ContactTidy | null>(null);
 async function checkNumbers() { busy = true; try { tidying = (await store.tidyContacts(true)).data; } catch (err) { toast.error((err as Error).message); } finally { busy = false; } }
 async function tidyNumbers() { busy = true; try { toast.success((await store.tidyContacts(false)).message); tidying = null; } catch (err) { toast.error((err as Error).message); } finally { busy = false; } }
 // Deleted, somebody leaves the list at once; the server refusing it brings them back.
 let removing = $state<Row | null>(null);
 async function remove() {
  const gone = removing; if (!gone) return;
  busy = true; removing = null;
  if (shown) shown = { ...shown, rows: rows.filter(r => r.who !== gone.who), of: { ...shown.of, total: total - 1 } };
  try { toast.success((await store.deleteContact(gone.id)).message); } catch (err) { toast.error((err as Error).message); void read(asks); } finally { busy = false; }
 }
</script>

{#snippet badge(r: Row)}{const k = $derived(kindOf[r.from])}<span class={['inline-flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 text-xs font-medium', k.tone]}><k.icon class="size-3"/>{k.label}</span>{/snippet}
{#snippet reach(r: Row)}
 {#if r.phones.length}<Button size="icon-sm" variant="ghost" href={tel(r.phones[0])} aria-label={`Call ${r.name}`} title={`Call ${r.phones[0]}`}><Phone/></Button><Button size="icon-sm" variant="ghost" href={wa(r.phones[0])} target="_blank" rel="noreferrer" aria-label={`WhatsApp ${r.name}`} title={`WhatsApp ${r.phones[0]}`}><MessageCircle/></Button>{/if}
 {#if r.email}<Button size="icon-sm" variant="ghost" href={`mailto:${r.email}`} aria-label={`Email ${r.name}`} title={r.email}><Mail/></Button>{/if}
 {#if writable}<Button size="icon-sm" variant="ghost" aria-label={`Tags of ${r.name}`} title="Tags" onclick={() => { chosen = tagIds(r); tagging = r; }}><Tag/></Button>{/if}
 {#if writable && r.from === 'added'}<Button size="icon-sm" variant="ghost" aria-label={`Edit ${r.name}`} title="Edit" disabled={busy} onclick={() => openForm(r)}><Pencil/></Button><Button size="icon-sm" variant="ghost" class="text-destructive" aria-label={`Delete ${r.name}`} title="Delete" disabled={busy} onclick={() => removing = r}><Trash2/></Button>{/if}
{/snippet}
{#snippet named(r: Row)}{#if r.from === 'customers' || r.from === 'employees'}<a class="font-medium hover:underline" translate="no" href={`/${r.from}/${r.id}`}>{r.name}</a>{:else}<span class="font-medium" translate="no">{r.name}</span>{/if}{/snippet}
{#snippet worn(r: Row)}{#if r.tags.length}<div class="mt-1 flex flex-wrap gap-1" translate="no">{#each r.tags as { id, name } (id)}<button type="button" class={[badgeVariants({ variant: 'secondary' }), 'max-w-full cursor-pointer hover:bg-secondary/80']} onclick={() => findTag(name)}><span class="truncate">{name}</span></button>{/each}</div>{/if}{/snippet}

<div class="grid gap-4">
 <div class="flex flex-wrap items-start justify-between gap-3">
  <div><h2 class="flex items-center gap-2 text-2xl font-semibold tracking-tight"><BookUser class="size-5"/>Contacts</h2><p class="label">Everyone you have a number for: customers, employees, retail buyers and the contacts you add here, such as a courier or a hallmarking centre.</p></div>
  <div class="flex flex-wrap gap-2">{#if writable || store.contactTags.length}<Button variant="outline" onclick={() => tagsOpen = true}><Tags data-icon="inline-start"/>Tags</Button>{/if}{#if store.root && shown?.of.everyone}<Button variant="outline" disabled={busy} title="Choose contacts and save them as a file for a phone" onclick={openSend}><Download data-icon="inline-start"/>Export .vcf</Button>{/if}{#if writable && shown?.of.added}<Button variant="outline" disabled={busy} title="Take +91 and 0 off the numbers, and duplicates out of the list" onclick={checkNumbers}><Eraser data-icon="inline-start"/>Tidy numbers</Button>{/if}{#if writable}<input class="sr-only" type="file" tabindex="-1" aria-hidden="true" accept=".vcf,text/vcard,text/x-vcard" bind:this={picker} onchange={pickVcf}/><Button variant="outline" disabled={reading} title="Bring in the contacts of a phone" onclick={() => picker?.click()}><Upload data-icon="inline-start"/>{reading ? 'Reading…' : 'Upload .vcf'}</Button><Button onclick={() => openForm()}><Plus data-icon="inline-start"/>Add contact</Button>{/if}</div>
 </div>

 <Tabs.Root bind:value={tab}><Tabs.List variant="line" class="no-scrollbar h-auto w-full justify-start gap-1 overflow-x-auto overflow-y-hidden border-b bg-transparent p-0" aria-label="Contacts">
  {#each tabs as [value, label] (value)}<Tabs.Trigger {value} class="flex-none shrink-0 px-3 py-2 text-sm font-medium">{shown ? `${label} (${shown.of.counts[value]})` : label}</Tabs.Trigger>{/each}
 </Tabs.List></Tabs.Root>
 <div class="relative"><Search class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="pl-8" type="search" aria-label="Search contacts" placeholder="Search a name, number, city or tag, or write: silver wholesalers in Rajkot" maxlength={200} bind:value={q}/></div>
 {#if asked}<div class="flex flex-wrap items-center gap-1.5 text-sm" aria-live="polite">
  {#if asked.used.length}<span class="label">Looking for</span>{#each asked.used as word, i (i)}<span class={badgeVariants({ variant: 'secondary' })} translate="no">{word}</span>{/each}{/if}
  {#if asked.not.length}<span class="label">Leaving out</span>{#each asked.not as word, i (i)}<span class={badgeVariants({ variant: 'outline' })} translate="no">{word}</span>{/each}{/if}
  {#if asked.unknown.length}<span class="label">Nobody has</span>{#each asked.unknown as word, i (i)}<span class={[badgeVariants({ variant: 'outline' }), 'text-muted-foreground line-through']} translate="no">{word}</span>{/each}{/if}
  {#if asked.near && total}<span class="label">Nobody has all of these, so the nearest show first.</span>{/if}
 </div>{/if}

 {#snippet failed()}<div class="grid justify-items-center gap-2 rounded-2xl border px-4 py-6 text-center text-sm" role="alert"><p class="text-destructive">{loadError}</p><Button size="sm" variant="outline" onclick={() => { loadError = ''; void read(asks); }}>Try again</Button></div>{/snippet}
 {#if !shown}{#if loadError}{@render failed()}{:else}<PageSkeleton rows={8}/>{/if}
 {:else if !total}
  <div class="grid justify-items-center gap-2 rounded-2xl border bg-white px-4 py-10 text-center"><BookUser class="text-muted-foreground size-6"/><p class="label">{q.trim() ? 'Nobody matches your search.' : tab === 'added' ? 'No contacts added yet.' : 'Nobody here yet.'}</p>{#if writable}<Button size="sm" variant="outline" onclick={() => openForm()}><Plus data-icon="inline-start"/>Add contact</Button>{/if}</div>
 {:else}
  <div class={['hidden overflow-x-auto rounded-2xl border bg-white transition-opacity md:block', waiting && 'opacity-60']} aria-busy={waiting}><Table.Root class="data-table w-full"><thead><tr><th>Name</th><th>Kind</th><th>Phone</th><th>Email</th><th>City</th><th><span class="sr-only">Actions</span></th></tr></thead><tbody>
   {#each rows as r (r.who)}<tr>
    <td>{@render named(r)}{#if r.businessName || r.about}<div class="label" translate="no">{[r.businessName, r.about].filter(Boolean).join(' · ')}</div>{/if}{@render worn(r)}</td>
    <td>{@render badge(r)}</td>
    <td class="tabular-nums" translate="no">{#each r.phones as p, i (i)}<a class="block whitespace-nowrap hover:underline" href={tel(p)}>{p}</a>{:else}<span class="label">None</span>{/each}</td>
    <td class="break-all" translate="no">{r.email}</td>
    <td translate="no" title={r.address || undefined}>{place(r)}</td>
    <td class="text-right whitespace-nowrap">{@render reach(r)}</td>
   </tr>{/each}
  </tbody></Table.Root></div>
  <ul class={['grid gap-2 transition-opacity md:hidden', waiting && 'opacity-60']} aria-busy={waiting}>{#each rows as r (r.who)}<li class="grid gap-1.5 rounded-2xl border bg-white p-3">
   <div class="flex items-start justify-between gap-2"><div class="min-w-0">{@render named(r)}{#if r.businessName || r.about}<div class="label truncate" translate="no">{[r.businessName, r.about].filter(Boolean).join(' · ')}</div>{/if}{@render worn(r)}</div>{@render badge(r)}</div>
   {#if r.phones.length}<div class="flex flex-wrap gap-x-3 text-sm tabular-nums" translate="no">{#each r.phones as p, i (i)}<a class="hover:underline" href={tel(p)}>{p}</a>{/each}</div>{/if}
   <div class="flex items-center justify-between gap-2"><span class="label flex min-w-0 items-center gap-1 truncate" translate="no">{#if place(r)}<MapPin class="size-3 shrink-0"/>{place(r)}{/if}</span><span class="flex shrink-0 gap-1">{@render reach(r)}</span></div>
  </li>{/each}</ul>
  {#if loadError}{@render failed()}
  {:else if rows.length < total}<div class="grid gap-2" role="status" aria-label="Loading…" {@attach end}><Skeleton class="h-12 rounded-2xl"/><Skeleton class="h-12 rounded-2xl"/></div>{/if}
  {#if total > size}<p class="label text-center tabular-nums">{rows.length} of {total}</p>{/if}
 {/if}
</div>

<Dialog.Root bind:open={formOpen}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-xl">
 <Dialog.Header><Dialog.Title>{editing ? `Edit ${editing.name}` : 'Add contact'}</Dialog.Title><Dialog.Description>A person or business to keep a number for.{#if !editing} Someone you bill or buy from is a <a class="underline" href="/customers/new">customer</a> instead.{/if}</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={save}>
  <div class="grid gap-3 sm:grid-cols-2">
   <label class="field"><span class="label">Name</span><Input required minlength={2} maxlength={120} autocomplete="off" bind:value={form.name} oninput={title} placeholder="Ramesh Patel"/></label>
   <label class="field"><span class="label">What they are (optional)</span><Input maxlength={60} bind:value={form.about} placeholder="Courier, hallmarking centre…"/></label>
   <label class="field"><span class="label">Phone (more than one: a comma between)</span><Input type="tel" inputmode="tel" maxlength={240} autocomplete="off" bind:value={form.phones} placeholder="98765 43210"/></label>
   <label class="field"><span class="label">Email (optional)</span><Input type="email" maxlength={254} autocomplete="off" bind:value={form.email}/></label>
   <label class="field sm:col-span-2"><span class="label">Business (optional)</span><Input maxlength={160} bind:value={form.businessName} oninput={title}/></label>
   <label class="field sm:col-span-2"><span class="label">Address (optional)</span><Input maxlength={300} bind:value={form.address}/></label>
   <label class="field"><span class="label">City (optional)</span><Input maxlength={80} bind:value={form.city} oninput={title}/></label>
   <div class="field"><span class="label">State (optional)</span><StatePicker bind:value={form.state}/></div>
   <label class="field sm:col-span-2"><span class="label">Notes (optional)</span><Textarea rows={2} maxlength={1000} bind:value={form.notes}/></label>
   <div class="field sm:col-span-2"><span class="label">Tags (optional)</span><ContactTagPicker {store} bind:value={formTags}/></div>
  </div>
  {#if error && formOpen}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
  <Dialog.Footer class="gap-2"><Button type="button" variant="ghost" onclick={() => formOpen = false}>Cancel</Button><Button type="submit" disabled={busy}>{busy ? 'Saving…' : 'Save'}</Button></Dialog.Footer>
 </form>
</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!removing} onOpenChange={o => { if (!o) removing = null; }}><Dialog.Content class="sm:max-w-md">
 <Dialog.Header><Dialog.Title>Delete {removing?.name}?</Dialog.Title><Dialog.Description>The contact leaves the list. The activity log keeps a copy.</Dialog.Description></Dialog.Header>
 <div class="flex justify-end gap-2"><Button variant="ghost" onclick={() => removing = null}>Keep</Button><Button variant="destructive" disabled={busy} onclick={remove}>{busy ? 'Deleting…' : 'Delete'}</Button></div>
</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!tidying} onOpenChange={o => { if (!o && !busy) tidying = null; }}><Dialog.Content class="sm:max-w-md">
 <Dialog.Header><Dialog.Title>Tidy numbers</Dialog.Title><Dialog.Description>{tidying && tidying.numbers + tidying.contacts ? 'The contacts added here are put right. Customers and employees are not changed.' : 'Every number is written one way, and nobody is in the list twice.'}</Dialog.Description></Dialog.Header>
 {#if tidying}{const n = $derived(tidying)}{#if n.numbers + n.contacts}<dl class="grid divide-y overflow-hidden rounded-2xl border text-sm">
   {#each [['Numbers to write without +91, 0 or spaces', n.numbers], ['Duplicate contacts to remove', n.contacts]] as [label, count] (label)}<div class="flex items-center justify-between gap-3 px-3 py-2"><dt>{label}</dt><dd class="font-semibold tabular-nums">{count}</dd></div>{/each}
  </dl>
  {#if n.contacts}<p class="label">Of the contacts with the same number the oldest stays, with the numbers, details and tags of the others. The activity log keeps a copy of those removed.</p>{/if}{/if}
  <div class="flex justify-end gap-2"><Button variant="ghost" disabled={busy} onclick={() => tidying = null}>{n.numbers + n.contacts ? 'Cancel' : 'Close'}</Button>{#if n.numbers + n.contacts}<Button disabled={busy} onclick={tidyNumbers}>{busy ? 'Saving…' : 'Tidy now'}</Button>{/if}</div>{/if}
</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!bringing} onOpenChange={o => { if (!o && !busy) bringing = null; }}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg">
 <Dialog.Header><Dialog.Title>Add the contacts of this file?</Dialog.Title><Dialog.Description class="break-all" translate="no">{bringing?.file}</Dialog.Description></Dialog.Header>
 {#if bringing}{const n = $derived(bringing.counts)}
  <dl class="grid divide-y overflow-hidden rounded-2xl border text-sm">
   {#each [['New contacts', n.created, ''], ['Already here, new number or details added', n.updated, ''], ['Already here, nothing new', n.same, ''], ['Left out: no phone number or email', n.skipped, 'text-muted-foreground']] as [label, count, tone] (label)}{#if count || label === 'New contacts'}<div class={['flex items-center justify-between gap-3 px-3 py-2', tone]}><dt>{label}</dt><dd class="font-semibold tabular-nums">{count}</dd></div>{/if}{/each}
  </dl>
  <p class="label">Someone you already have is not added twice: a second number is added to the same person.</p>
  {#if n.created + n.updated}{#if choosing}<ContactsChoose people={comingList} bind:value={coming}/>{:else}<Button variant="outline" size="sm" class="justify-self-start" onclick={() => choosing = true}>Choose which contacts</Button>{/if}{/if}
  <div class="flex justify-end gap-2"><Button variant="ghost" disabled={busy} onclick={() => bringing = null}>{n.created + n.updated ? 'Cancel' : 'Close'}</Button>{#if n.created + n.updated}<Button disabled={busy || !coming.size} onclick={bring}>{busy ? 'Saving…' : coming.size < bringing.contacts.length ? `Add ${coming.size} to Contacts` : 'Add to Contacts'}</Button>{/if}</div>
 {/if}
</Dialog.Content></Dialog.Root>

<Dialog.Root bind:open={sending}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg">
 <Dialog.Header><Dialog.Title>Export contacts</Dialog.Title><Dialog.Description>Tick who goes in the .vcf file. Open it on a phone, or in Google Contacts or Outlook, to add them there.</Dialog.Description></Dialog.Header>
 <ContactsChoose people={sendList} bind:value={going}/>
 <div class="flex justify-end gap-2"><Button variant="ghost" onclick={() => sending = false}>Cancel</Button><Button disabled={!going.size} onclick={send}><Download data-icon="inline-start"/>{going.size === 1 ? 'Export 1 contact' : `Export ${going.size} contacts`}</Button></div>
</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!tagging} onOpenChange={o => { if (!o) tagging = null; }}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-md">
 <Dialog.Header><Dialog.Title>Tags</Dialog.Title><Dialog.Description translate="no">{tagging?.name}</Dialog.Description></Dialog.Header>
 <ContactTagPicker {store} bind:value={chosen}/>
 <div class="flex justify-end gap-2"><Button variant="ghost" onclick={() => tagging = null}>Cancel</Button><Button disabled={busy} onclick={saveTags}>{busy ? 'Saving…' : 'Save'}</Button></div>
</Dialog.Content></Dialog.Root>

<ContactTags {store} bind:open={tagsOpen} {writable} onfind={findTag}/>
