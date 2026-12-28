<script lang="ts">
 import { onMount, untrack } from 'svelte';
 import { BookUser, Download, Eraser, HardHat, Mail, MapPin, MessageCircle, Pencil, Phone, Plus, Search, Store, Tag, Tags, Trash2, Upload, Users } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as Table from '$lib/components/ui/table';
 import * as Tabs from '$lib/components/ui/tabs';
 import { Button } from '$lib/components/ui/button';
 import { badgeVariants } from '$lib/components/ui/badge';
 import { Input } from '$lib/components/ui/input';
 import { Textarea } from '$lib/components/ui/textarea';
 import ContactsChoose from './ContactsChoose.svelte';
 import ContactTagPicker from './ContactTagPicker.svelte';
 import ContactTags from './ContactTags.svelte';
 import StatePicker from './StatePicker.svelte';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { contactIndex } from '$lib/contactsearch';
 import type { RetailBuyer } from '$lib/retailbuyers';
 import { validEmail, validPhone, title } from '$lib/validate';
 import { readVcf, writeVcf } from '$lib/vcf';
 import { canRead, isSelfEmployee, type Contact, type ContactImport, type ContactInput, type ContactTidy } from '$lib/types';
 import { downloading, saveFile } from '$lib/waiting.svelte';
 import { pageMemory } from '$lib/router.svelte';
 // /contacts (Sales → Contacts, contacts.rs): everyone the company has a number for, in one list: its customers, its employees, the
 // buyers on its retail bills, and the contacts added here (a courier, a hallmarking centre), who are none of those. The first three
 // are read from their own records and changed there; only added contacts are changed here. A role sees the kinds it may read.
 // Anyone in the list can have tags (contact_tags.rs), whoever keeps their record, and is found by them.
 let { store, writable }: { store: WorkspaceStore; writable: boolean } = $props();
 let role = $derived(store.user?.role ?? '');
 // Come back to, the page stands as it was left, with the contacts already in memory.
 const memory = pageMemory<{ tab: Tab; q: string; limit: number }>('contacts'), was = memory.was;
 let loadError = $state(''); let ready = $state(!!was);
 onMount(() => { store.loadContacts().then(() => { loadError = ''; }).catch(e => { loadError = (e as Error).message; }).finally(() => { ready = true; }); });

 type From = 'customers' | 'employees' | 'retail' | 'added';
 // who names the person for their tags: where they are from, and their ID there.
 // known: a retail buyer whose number is a customer's or an added contact's is that person, and so is an added contact whose number is a
 // customer's or an employee's: All lists each once.
 type Row = { key: string; who: string; from: From; name: string; business: string; about: string; phones: string[]; email: string; address: string; city: string; state: string; href?: string; contact?: Contact; known?: boolean };
 const last10 = (p: string) => p.replace(/\D/g, '').slice(-10);
 // The retail counter's buyers, read back from its bills by the server, and again after a change to the records.
 let buyers = $state.raw<RetailBuyer[]>([]);
 $effect(() => { void store.refreshed; if (canRead(role, 'retail')) untrack(() => void store.retailBuyers().then(b => { buyers = b; }).catch(() => { /* the rest of the list stands */ })); });
 let rows = $derived.by(() => {
  const out: Row[] = [], known = new Set(store.contacts.flatMap(c => (c.phones ?? []).map(last10))), onRecord = new Set<string>();
  for (const r of store.records) {
   if (r.is_delete) continue;
   if (r.kind === 'customers') { for (const p of r.phones ?? []) { known.add(last10(p)); onRecord.add(last10(p)); } out.push({ key: r.id, who: `customers:${r.id}`, from: 'customers', name: r.name, business: r.businessName ?? '', about: r.code ?? '', phones: r.phones ?? [], email: r.email ?? '', address: r.address ?? '', city: r.city ?? '', state: r.state ?? '', href: `/customers/${r.id}` }); }
   else if (r.kind === 'employees' && !isSelfEmployee(r)) { for (const p of r.phones ?? []) onRecord.add(last10(p)); out.push({ key: r.id, who: `employees:${r.id}`, from: 'employees', name: r.name, business: r.businessName ?? '', about: r.code ?? '', phones: r.phones ?? [], email: r.email ?? '', address: r.address ?? '', city: r.city ?? '', state: r.state ?? '', href: `/employees/${r.id}` }); }
  }
  for (const b of buyers) out.push({ key: `retail:${b.key}`, who: `retail:${b.key}`, from: 'retail', name: b.name, business: b.businessName, about: `${b.bills} bill${b.bills === 1 ? '' : 's'}`, phones: b.phones, email: '', address: '', city: b.city, state: b.state, known: b.phones.some(p => known.has(last10(p))) });
  for (const c of store.contacts) out.push({ key: c.id, who: `added:${c.id}`, from: 'added', name: c.name, business: c.businessName ?? '', about: c.about ?? '', phones: c.phones ?? [], email: c.email ?? '', address: c.address ?? '', city: c.city ?? '', state: c.state ?? '', contact: c, known: (c.phones ?? []).some(p => onRecord.has(last10(p))) });
  return out.sort((a, b) => a.name.localeCompare(b.name, 'en', { sensitivity: 'base' }));
 });

 type Tab = 'all' | From;
 let tabs = $derived(([['all', 'All'], ['customers', 'Customers'], ['employees', 'Employees'], ['retail', 'Retail buyers'], ['added', 'Added here']] as [Tab, string][]).filter(([t]) => (t !== 'employees' && t !== 'retail') || canRead(role, t)));
 const kindOf: Record<From, { label: string; icon: typeof Users; tone: string }> = {
  customers: { label: 'Customer', icon: Users, tone: 'bg-blue-500/10 text-blue-700' }, employees: { label: 'Employee', icon: HardHat, tone: 'bg-amber-500/15 text-amber-800' },
  retail: { label: 'Retail buyer', icon: Store, tone: 'bg-emerald-500/15 text-emerald-700' }, added: { label: 'Contact', icon: BookUser, tone: 'bg-muted text-foreground' },
 };
 let tagById = $derived(new Map(store.contactTags.map(t => [t.id, t.name])));
 const tagsOf = (r: Row) => (store.tagged[r.who] ?? []).map(id => tagById.get(id) ?? '').filter(Boolean);
 let tagCounts = $derived.by(() => { const n = new Map<string, number>(); for (const r of rows) for (const id of store.tagged[r.who] ?? []) n.set(id, (n.get(id) ?? 0) + 1); return n; });
 let tab = $state<Tab>(was?.tab ?? 'all'); let q = $state(was?.q ?? ''); let limit = $state(was?.limit ?? 100);
 $effect(() => memory.keep({ tab, q, limit }));
 const inTab = (r: Row, t: Tab) => t === 'all' ? !r.known : r.from === t;
 // The search reads what is typed as a sentence too: the tags, places and kinds it names, whatever stands between them.
 let index = $derived(contactIndex(rows.map(r => ({ key: r.key, text: `${r.name} ${r.business} ${r.about} ${r.address} ${r.city} ${r.state} ${kindOf[r.from].label} ${r.contact?.notes ?? ''}`, tags: tagsOf(r) })), store.contactTags.map(t => t.name)));
 const isNumber = (t: string) => /^[\d\s()+-]+$/.test(t);
 let read = $derived(q.trim() && !isNumber(q) ? index(q) : null);
 // Words match anywhere in what is shown; a number typed with spaces or +91 finds the phone however it was written.
 let plain = $derived.by(() => {
  const typed = q.trim().toLowerCase(), words = typed.split(/\s+/).filter(Boolean), number = isNumber(typed) ? typed.replace(/\D/g, '') : '';
  if (!words.length) return rows;
  return rows.filter(r => (number.length >= 3 && r.phones.some(p => { const d = p.replace(/\D/g, ''); return d.includes(number) || (number.length > 10 && d.slice(-10) === number.slice(-10)); }))
   || (t => words.every(w => t.includes(w)))(`${r.name} ${r.business} ${r.about} ${r.phones.join(' ')} ${r.email} ${r.address} ${r.city} ${r.state} ${r.contact?.notes ?? ''} ${tagsOf(r).join(' ')}`.toLowerCase()));
 });
 // near: nobody answers all that was asked, so the nearest are shown, the best first.
 let near = $derived(!!read && !read.whole && (!plain.length || !!read.not.length));
 let found = $derived.by(() => {
  if (!read) return plain;
  if (near || read.not.length) { const by = new Map(rows.map(r => [r.key, r])); return read.keys.flatMap(k => by.get(k) ?? []); }
  if (!read.whole || (read.unknown.length && plain.length)) return plain;
  const keys = new Set([...read.keys, ...plain.map(r => r.key)]);
  return rows.filter(r => keys.has(r.key));
 });
 // What a sentence was read as, under the search box; one word says it itself.
 let asked = $derived(read && q.trim().includes(' ') && read.used.length + read.not.length ? read : null);
 let shown = $derived(found.filter(r => inTab(r, tab)));
 const count = (t: Tab) => found.filter(r => inTab(r, t)).length;
 const tel = (p: string) => `tel:${p.replace(/[^\d+]/g, '')}`;
 const wa = (p: string) => { const d = p.replace(/\D/g, ''); return `https://wa.me/${d.length === 10 ? '91' + d : d}`; };
 const place = (r: Row) => [r.city, r.state].filter(Boolean).join(', ');

 let formOpen = $state(false); let editing = $state<Contact | null>(null); let busy = $state(false); let error = $state('');
 const blank = () => ({ name: '', businessName: '', about: '', phones: '', email: '', address: '', city: '', state: '', notes: '' });
 // The tags chosen on the form, and those chosen for anyone else in the list (tagging).
 let formTags = $state<string[]>([]); let tagging = $state<Row | null>(null); let chosen = $state<string[]>([]); let tagsOpen = $state(false);
 let form = $state(blank());
 function openForm(c?: Contact) {
  editing = c ?? null; error = ''; formTags = [...(c ? store.tagged[`added:${c.id}`] ?? [] : [])];
  form = c ? { name: c.name, businessName: c.businessName ?? '', about: c.about ?? '', phones: (c.phones ?? []).join(', '), email: c.email ?? '', address: c.address ?? '', city: c.city ?? '', state: c.state ?? '', notes: c.notes ?? '' } : blank();
  // A number or name just searched for and not found is most likely the one to add.
  if (!c && q.trim() && !shown.length) { if (/^[\d\s()+-]+$/.test(q.trim())) form.phones = q.trim(); else form.name = q.trim(); }
  formOpen = true;
 }
 const sameTags = (a: string[], b: string[]) => a.length === b.length && a.every(id => b.includes(id));
 async function saveTags() {
  if (!tagging) return;
  busy = true;
  try { toast.success((await store.tagContact(tagging.who, chosen)).message); tagging = null; } catch (e) { toast.error((e as Error).message); } finally { busy = false; }
 }
 const findTag = (name: string) => { q = name; tab = 'all'; limit = 100; };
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
   const saved = await store.saveContact(input, editing?.id), who = `added:${saved.data.id}`;
   toast.success(saved.message); formOpen = false;
   // The contact is saved by now, so a failure here is about its tags alone.
   if (!sameTags(formTags, store.tagged[who] ?? [])) await store.tagContact(who, formTags).catch(e => toast.error((e as Error).message));
  }
  catch (err) { error = (err as Error).message; } finally { busy = false; }
 }
 // Going out: the people ticked, as a .vcf file a phone, Google or Outlook takes in, which only the root account makes. It is written here
 // and nothing is sent anywhere. The list opens with those the page shows ticked, so a search or a tab can be exported as it is, and anybody can be ticked or left out.
 let sending = $state(false); let going = $state.raw(new Set<string>());
 // Someone without a number or an email has nothing to put in a phone, and a retail buyer who is a customer too goes out once.
 let sendable = $derived(rows.filter(r => !r.known && (r.phones.length || r.email)));
 let sendList = $derived(sending ? sendable.map(r => ({ key: r.key, name: r.name, about: [r.business, place(r)].filter(Boolean).join(' · '), phone: r.phones[0] ?? r.email, kind: kindOf[r.from].label, tags: tagsOf(r) })) : []);
 function openSend() { const now = new Set(shown.map(r => r.key)); going = new Set(sendable.filter(r => now.has(r.key)).map(r => r.key)); sending = true; }
 const send = () => downloading('contacts', async () => {
  const people = sendable.filter(r => going.has(r.key));
  if (!people.length) return;
  const text = writeVcf(people.map(r => ({ name: r.name, business: r.business, about: r.contact?.about, phones: r.phones, email: r.email, address: r.address, city: r.city, state: r.state, notes: r.contact?.notes, tags: tagsOf(r) })));
  saveFile(new Blob([text], { type: 'text/vcard;charset=utf-8' }), `${store.company.name.replace(/[^\p{L}\p{N} _-]/gu, '').trim() || 'AnnexOne'} contacts.vcf`, people.length === 1 ? '1 contact exported' : `${people.length} contacts exported`);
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
 let removing = $state<Contact | null>(null);
 async function remove() { if (!removing) return; const gone = removing; busy = true; removing = null; try { toast.success((await store.deleteContact(gone)).message); } catch (err) { toast.error((err as Error).message); } finally { busy = false; } }
</script>

{#snippet badge(r: Row)}{const k = $derived(kindOf[r.from])}<span class={['inline-flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 text-xs font-medium', k.tone]}><k.icon class="size-3"/>{k.label}</span>{/snippet}
{#snippet reach(r: Row)}
 {#if r.phones.length}<Button size="icon-sm" variant="ghost" href={tel(r.phones[0])} aria-label={`Call ${r.name}`} title={`Call ${r.phones[0]}`}><Phone/></Button><Button size="icon-sm" variant="ghost" href={wa(r.phones[0])} target="_blank" rel="noreferrer" aria-label={`WhatsApp ${r.name}`} title={`WhatsApp ${r.phones[0]}`}><MessageCircle/></Button>{/if}
 {#if r.email}<Button size="icon-sm" variant="ghost" href={`mailto:${r.email}`} aria-label={`Email ${r.name}`} title={r.email}><Mail/></Button>{/if}
 {#if writable}<Button size="icon-sm" variant="ghost" aria-label={`Tags of ${r.name}`} title="Tags" onclick={() => { chosen = [...(store.tagged[r.who] ?? [])]; tagging = r; }}><Tag/></Button>{/if}
 {#if writable && r.contact}{const c = $derived(r.contact)}<Button size="icon-sm" variant="ghost" aria-label={`Edit ${r.name}`} title="Edit" disabled={busy} onclick={() => openForm(c)}><Pencil/></Button><Button size="icon-sm" variant="ghost" class="text-destructive" aria-label={`Delete ${r.name}`} title="Delete" disabled={busy} onclick={() => removing = c}><Trash2/></Button>{/if}
{/snippet}
{#snippet named(r: Row)}{#if r.href}<a class="font-medium hover:underline" translate="no" href={r.href}>{r.name}</a>{:else}<span class="font-medium" translate="no">{r.name}</span>{/if}{/snippet}
{#snippet worn(r: Row)}{const names = $derived(tagsOf(r))}{#if names.length}<div class="mt-1 flex flex-wrap gap-1" translate="no">{#each names as name (name)}<button type="button" class={[badgeVariants({ variant: 'secondary' }), 'max-w-full cursor-pointer hover:bg-secondary/80']} onclick={() => findTag(name)}><span class="truncate">{name}</span></button>{/each}</div>{/if}{/snippet}

<div class="grid gap-4">
 <div class="flex flex-wrap items-start justify-between gap-3">
  <div><h2 class="flex items-center gap-2 text-xl font-semibold"><BookUser class="size-5"/>Contacts</h2><p class="label">Everyone you have a number for: customers, employees, retail buyers and the contacts you add here, such as a courier or a hallmarking centre.</p></div>
  <div class="flex flex-wrap gap-2">{#if writable || store.contactTags.length}<Button variant="outline" onclick={() => tagsOpen = true}><Tags data-icon="inline-start"/>Tags</Button>{/if}{#if store.root && sendable.length}<Button variant="outline" title="Choose contacts and save them as a file for a phone" onclick={openSend}><Download data-icon="inline-start"/>Export .vcf</Button>{/if}{#if writable && store.contacts.length}<Button variant="outline" disabled={busy} title="Take +91 and 0 off the numbers, and duplicates out of the list" onclick={checkNumbers}><Eraser data-icon="inline-start"/>Tidy numbers</Button>{/if}{#if writable}<input class="sr-only" type="file" tabindex="-1" aria-hidden="true" accept=".vcf,text/vcard,text/x-vcard" bind:this={picker} onchange={pickVcf}/><Button variant="outline" disabled={reading} title="Bring in the contacts of a phone" onclick={() => picker?.click()}><Upload data-icon="inline-start"/>{reading ? 'Reading…' : 'Upload .vcf'}</Button><Button onclick={() => openForm()}><Plus data-icon="inline-start"/>Add contact</Button>{/if}</div>
 </div>
 {#if loadError}<p class="text-destructive rounded-lg border px-3 py-2 text-sm" role="alert">The contacts added here did not load: {loadError}</p>{/if}

 <Tabs.Root bind:value={tab} onValueChange={() => limit = 100}><Tabs.List variant="line" class="no-scrollbar h-auto w-full justify-start gap-1 overflow-x-auto overflow-y-hidden border-b bg-transparent p-0" aria-label="Contacts">
  {#each tabs as [value, label] (value)}<Tabs.Trigger {value} class="flex-none shrink-0 px-3 py-2 text-sm font-medium">{label} ({count(value)})</Tabs.Trigger>{/each}
 </Tabs.List></Tabs.Root>
 <div class="relative"><Search class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2"/><Input class="pl-8" type="search" aria-label="Search contacts" placeholder="Search a name, number, city or tag, or write: silver wholesalers in Rajkot" bind:value={q} oninput={() => limit = 100}/></div>
 {#if asked}<div class="flex flex-wrap items-center gap-1.5 text-sm" aria-live="polite">
  {#if asked.used.length}<span class="label">Looking for</span>{#each asked.used as word, i (i)}<span class={badgeVariants({ variant: 'secondary' })} translate="no">{word}</span>{/each}{/if}
  {#if asked.not.length}<span class="label">Leaving out</span>{#each asked.not as word, i (i)}<span class={badgeVariants({ variant: 'outline' })} translate="no">{word}</span>{/each}{/if}
  {#if asked.unknown.length && !(plain.length && !asked.not.length)}<span class="label">Nobody has</span>{#each asked.unknown as word, i (i)}<span class={[badgeVariants({ variant: 'outline' }), 'text-muted-foreground line-through']} translate="no">{word}</span>{/each}{/if}
  {#if near && shown.length}<span class="label">Nobody has all of these, so the nearest show first.</span>{/if}
 </div>{/if}

 {#if !ready}<p class="label rounded-lg border bg-white py-12 text-center">Loading contacts…</p>
 {:else if !shown.length}
  <div class="grid justify-items-center gap-2 rounded-lg border bg-white px-4 py-10 text-center"><BookUser class="text-muted-foreground size-6"/><p class="label">{q.trim() ? 'Nobody matches your search.' : tab === 'added' ? 'No contacts added yet.' : 'Nobody here yet.'}</p>{#if writable}<Button size="sm" variant="outline" onclick={() => openForm()}><Plus data-icon="inline-start"/>Add contact</Button>{/if}</div>
 {:else}
  <div class="hidden overflow-x-auto rounded-lg border bg-white md:block"><Table.Root class="data-table w-full"><thead><tr><th>Name</th><th>Kind</th><th>Phone</th><th>Email</th><th>City</th><th><span class="sr-only">Actions</span></th></tr></thead><tbody>
   {#each shown.slice(0, limit) as r (r.key)}<tr>
    <td>{@render named(r)}{#if r.business || r.about}<div class="label" translate="no">{[r.business, r.about].filter(Boolean).join(' · ')}</div>{/if}{@render worn(r)}</td>
    <td>{@render badge(r)}</td>
    <td class="tabular-nums" translate="no">{#each r.phones as p, i (i)}<a class="block whitespace-nowrap hover:underline" href={tel(p)}>{p}</a>{:else}<span class="label">None</span>{/each}</td>
    <td class="break-all" translate="no">{r.email}</td>
    <td translate="no" title={r.address || undefined}>{place(r)}</td>
    <td class="text-right whitespace-nowrap">{@render reach(r)}</td>
   </tr>{/each}
  </tbody></Table.Root></div>
  <ul class="grid gap-2 md:hidden">{#each shown.slice(0, limit) as r (r.key)}<li class="grid gap-1.5 rounded-lg border bg-white p-3">
   <div class="flex items-start justify-between gap-2"><div class="min-w-0">{@render named(r)}{#if r.business || r.about}<div class="label truncate" translate="no">{[r.business, r.about].filter(Boolean).join(' · ')}</div>{/if}{@render worn(r)}</div>{@render badge(r)}</div>
   {#if r.phones.length}<div class="flex flex-wrap gap-x-3 text-sm tabular-nums" translate="no">{#each r.phones as p, i (i)}<a class="hover:underline" href={tel(p)}>{p}</a>{/each}</div>{/if}
   <div class="flex items-center justify-between gap-2"><span class="label flex min-w-0 items-center gap-1 truncate" translate="no">{#if place(r)}<MapPin class="size-3 shrink-0"/>{place(r)}{/if}</span><span class="flex shrink-0 gap-1">{@render reach(r)}</span></div>
  </li>{/each}</ul>
  {#if shown.length > limit}<Button variant="outline" class="justify-self-center" onclick={() => limit += 200}>Show more ({shown.length - limit} left)</Button>{/if}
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
 {#if tidying}{const n = $derived(tidying)}{#if n.numbers + n.contacts}<dl class="grid divide-y rounded-lg border text-sm">
   {#each [['Numbers to write without +91, 0 or spaces', n.numbers], ['Duplicate contacts to remove', n.contacts]] as [label, count] (label)}<div class="flex items-center justify-between gap-3 px-3 py-2"><dt>{label}</dt><dd class="font-semibold tabular-nums">{count}</dd></div>{/each}
  </dl>
  {#if n.contacts}<p class="label">Of the contacts with the same number the oldest stays, with the numbers, details and tags of the others. The activity log keeps a copy of those removed.</p>{/if}{/if}
  <div class="flex justify-end gap-2"><Button variant="ghost" disabled={busy} onclick={() => tidying = null}>{n.numbers + n.contacts ? 'Cancel' : 'Close'}</Button>{#if n.numbers + n.contacts}<Button disabled={busy} onclick={tidyNumbers}>{busy ? 'Saving…' : 'Tidy now'}</Button>{/if}</div>{/if}
</Dialog.Content></Dialog.Root>

<Dialog.Root open={!!bringing} onOpenChange={o => { if (!o && !busy) bringing = null; }}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg">
 <Dialog.Header><Dialog.Title>Add the contacts of this file?</Dialog.Title><Dialog.Description class="break-all" translate="no">{bringing?.file}</Dialog.Description></Dialog.Header>
 {#if bringing}{const n = $derived(bringing.counts)}
  <dl class="grid divide-y rounded-lg border text-sm">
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

<ContactTags {store} bind:open={tagsOpen} {writable} counts={tagCounts} onfind={findTag}/>
