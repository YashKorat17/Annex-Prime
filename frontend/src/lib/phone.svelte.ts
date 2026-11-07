import { toast } from 'svelte-sonner';
import { api, type Reply } from './api';
import { CallSession, getMedia } from './call.svelte';
import { tone } from './tone';
import { canWrite, type Call, type CallJoin, type User } from './types';
// The team's phone in this tab: it rings for calls this person may answer (a customer's call, if their role answers
// customers, or a team member calling them), and holds the call they are on. Rings come on the live stream
// (WorkspaceStore.onCall); calling and answering go through the API (calls.go). One call at a time.

type Joined = { call: Call; key: string; side: 'a' | 'b'; ice: RTCIceServer[] };

// What a call is about, in a few words: the product a customer called about, the link, or the invite's note.
export const callAbout = (c: Call) => [c.product && `About ${c.product}`, c.linkName && `From ${c.linkName}`, c.note].filter(Boolean).join(' · ');

class Phone {
 incoming = $state<Call[]>([]);
 session = $state<CallSession | null>(null);
 call = $state<Call | null>(null);
 busy = $state(false);
 private user: User | null = null;
 private stopTone: (() => void) | null = null;
 private timers = new Map<string, ReturnType<typeof setTimeout>>();

 attach(user: User | null) {
  this.user = user;
  if (user) return;
  for (const id of [...this.timers.keys()]) this.drop(id);
  void this.session?.hangUp();
 }

 // A ring, an answer or an end, from the live stream. A ring lasts at most a minute here, as on the API.
 hear(call: Call) {
  const me = this.user;
  if (!me) return;
  const mine = call.from.type === 'team' ? call.to.id === me.id : canWrite(me.role, 'customers');
  if (call.status !== 'ringing' || !mine || call.from.id === me.id) { this.drop(call.id); return; }
  if (this.incoming.some(c => c.id === call.id) || this.call?.id === call.id) return;
  this.incoming = [...this.incoming, call];
  this.timers.set(call.id, setTimeout(() => this.drop(call.id), 60000));
  this.ring();
  this.notify(call);
 }

 private drop(id: string) {
  clearTimeout(this.timers.get(id));
  this.timers.delete(id);
  this.incoming = this.incoming.filter(c => c.id !== id);
  this.ring();
 }

 // The ring sounds while a call waits and none is on; on a call, a new one shows without sound.
 private ring() {
  const want = this.incoming.length > 0 && !this.session;
  if (want && !this.stopTone) this.stopTone = tone('in');
  else if (!want && this.stopTone) { this.stopTone(); this.stopTone = null; }
 }

 // A system notification when the tab is in the background, if the person allowed them (Calls page).
 private notify(call: Call) {
  if (document.visibilityState === 'visible' || typeof Notification === 'undefined' || Notification.permission !== 'granted') return;
  try {
   const n = new Notification(`${call.video ? 'Video' : 'Voice'} call from ${call.from.name}`, { body: callAbout(call) || (call.from.type === 'visitor' ? 'A customer' : 'Your team'), tag: call.id });
   n.onclick = () => { focus(); n.close(); };
  } catch { /* phones show these only from a service worker */ }
 }

 private open(joined: Joined, video: boolean, media: MediaStream) {
  const join: CallJoin = { id: joined.call.id, key: joined.key, side: joined.side, video, ice: joined.ice };
  this.call = joined.call;
  const session = new CallSession(join, media, () => this.ended());
  this.session = session;
  this.ring();
  session.start();
 }
 private ended() { this.ring(); }
 // The end screen closes: the phone is free again.
 close() { if (this.session?.state !== 'ended') void this.session?.hangUp(); this.session = null; this.call = null; this.ring(); }

 async answer(call: Call, video: boolean) {
  if (this.session || this.busy) return;
  this.busy = true;
  let media: MediaStream | null = null;
  try {
   media = await getMedia(video);
   const { data } = await api<Reply<Joined>>(`/calls/${call.id}/answer`, 'POST');
   this.drop(call.id);
   this.open(data, video, media);
  } catch (e) { for (const t of media?.getTracks() ?? []) t.stop(); this.drop(call.id); toast.error((e as Error).message); }
  finally { this.busy = false; }
 }

 // A team call is declined for the caller to hear; a customer's call is only silenced here, as someone else may answer it.
 async decline(call: Call) {
  this.drop(call.id);
  if (call.from.type === 'team') await api(`/calls/${call.id}/decline`, 'POST').catch(e => toast.error((e as Error).message));
 }

 async start(person: { id: string; name: string }, video: boolean) {
  if (this.session) { toast.error('Put down the call you are on first'); return; }
  if (this.busy) return;
  this.busy = true;
  let media: MediaStream | null = null;
  try {
   media = await getMedia(video);
   const { data } = await api<Reply<Joined>>('/calls', 'POST', { to: person.id, video });
   this.open(data, video, media);
  } catch (e) { for (const t of media?.getTracks() ?? []) t.stop(); toast.error((e as Error).message); }
  finally { this.busy = false; }
 }
}

export const phone = new Phone();
