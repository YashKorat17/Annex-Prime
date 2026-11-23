<script lang="ts">
 import { onMount } from 'svelte';
 import { RefreshCw, ShieldAlert, ShieldCheck, ShieldX } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import type { WorkspaceStore } from '$lib/workspace.svelte';
 import { whenLabel, type SignInSafety } from '$lib/types';
 // The sign-in risk check's decisions on this account (the API's risk.go), newest first: every try to sign in, reset the password or
 // send a code with its email or username is scored on its browser, secure connection and past failures. Low risk goes through,
 // medium risk solves a quick check the app answers by itself, high risk is dropped, and five wrong tries lock that device for 15 minutes.
 let { store }: { store: WorkspaceStore } = $props();
 let data = $state<SignInSafety | null>(null); let error = $state(''); let busy = $state(false);
 async function load() { busy = true; error = ''; try { data = await store.signInSafety(); } catch (e) { error = (e as Error).message; } finally { busy = false; } }
 onMount(() => { void load(); });
 const tone: Record<string, string> = { low: 'bg-emerald-500/15 text-emerald-800', medium: 'bg-amber-500/15 text-amber-800', high: 'bg-red-500/15 text-red-700' };
 const words: Record<string, string> = { 'signed in': 'Signed in', 'went through': 'Went through', wrong: 'Wrong password, code or M-Pin', challenged: 'Asked to pass the quick check', dropped: 'Stopped', locked: 'Locked out' };
 let counts = $derived(data ? { wrong: data.events.filter(e => e.decision === 'wrong').length, stopped: data.events.filter(e => e.decision === 'dropped' || e.decision === 'locked').length } : null);
</script>
<div class="grid gap-3">
 <div class="flex flex-wrap items-start justify-between gap-2">
  <div class="grid gap-0.5"><h3 class="flex items-center gap-2 font-semibold"><ShieldCheck class="size-4"/>Sign-in safety</h3>
   <p class="label">Every try to sign in to your account, reset its password or get a code is checked first: the browser, its secure connection (TLS fingerprint) and how often it failed. Low risk goes straight in; medium risk passes a quick automatic check; high risk is stopped by the server before your password is even tried, so it never signs in and never shows among your devices. Five wrong tries lock that device and network for 15 minutes.</p></div>
  <Button size="sm" variant="outline" disabled={busy} onclick={load}><RefreshCw data-icon="inline-start"/>{busy ? 'Loading…' : 'Refresh'}</Button>
 </div>
 {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>
 {:else if data && counts}
  <div class="grid grid-cols-3 gap-2">
   <div class="rounded-md border px-3 py-2"><div class="label">Recent tries</div><div class="font-semibold tabular-nums">{data.events.length}</div></div>
   <div class="rounded-md border px-3 py-2"><div class="label">Wrong</div><div class={['font-semibold tabular-nums', counts.wrong && 'text-amber-700']}>{counts.wrong}{data.wrongNow ? ` · ${data.wrongNow} now` : ''}</div></div>
   <div class="rounded-md border px-3 py-2"><div class="label">Stopped</div><div class={['font-semibold tabular-nums', counts.stopped && 'text-red-700']}>{counts.stopped}</div></div>
  </div>
  {#if data.wrongNow >= data.lockAt}<p class="flex items-center gap-2 rounded-md bg-red-50 px-3 py-2 text-sm text-red-800"><ShieldAlert class="size-4 shrink-0"/>{data.wrongNow} wrong tries on your login in the last 15 minutes. If they were not you, change your password under Your account.</p>{/if}
  {#if data.events.length}<ul class="divide-y rounded-md border">
   {#each data.events as e, i (i)}<li class="grid gap-1 px-3 py-2 text-sm sm:grid-cols-[1fr_auto] sm:items-start">
    <div class="min-w-0"><div class="flex flex-wrap items-center gap-2"><span class="font-medium">{words[e.decision] ?? e.decision}</span><span class={['rounded px-1.5 py-0.5 text-xs font-medium capitalize', tone[e.level]]}>{e.level} risk · {e.score}</span><span class="label">{e.action}</span></div>
     <div class="label truncate">{e.device} · {e.ip}{e.reasons?.length ? ` · ${e.reasons.join(', ')}` : ''}</div></div>
    <span class="label whitespace-nowrap">{#if e.decision === 'dropped' || e.decision === 'locked'}<ShieldX class="mr-1 inline size-3.5 text-red-700"/>{/if}{whenLabel(e.at)}</span>
   </li>{/each}
  </ul>{:else}<p class="label">No sign-in tries on your email or username in the last 30 days.</p>{/if}
  <p class="label">Scores: under {data.medium} is low, {data.medium}–{data.high - 1} medium, {data.high} and up high. Decisions are kept for 30 days.</p>
 {:else}<p class="label">Loading…</p>{/if}
</div>
