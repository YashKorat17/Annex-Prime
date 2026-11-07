import { pub } from './api';
import type { CallJoin } from './types';
// One call in this browser: the camera and microphone, the connection to the other side (WebRTC), and the API's call
// channel that sets it up (calls.go). Side a rang; once b listens it says ready, a makes the offer and b answers. Sound and
// picture then go straight between the two browsers (or through the TURN relay), encrypted; the API sees none of them.
// Chat, products shown on camera and a customer asking to see one travel on the call's own data channel.

export type CallState = 'ringing' | 'connecting' | 'live' | 'reconnecting' | 'ended';
// How a call ended, for its last screen: ended, missed, declined, cancelled, lost (the connection dropped) or failed (it never connected).
export type CallEnd = 'ended' | 'missed' | 'declined' | 'cancelled' | 'lost' | 'failed';
// A product held up to the camera, as the other side sees it: words and a small photo (a JPEG data URL).
export interface ShownProduct { id: string; name: string; code?: string; group?: string; purity?: string; weight?: string; photo?: string }
type CallNote = { t: 'chat'; text: string } | { t: 'show'; product: ShownProduct } | { t: 'ask'; id: string; name: string } | { t: 'media'; muted: boolean; camera: boolean };
export interface ChatLine { mine: boolean; text: string; at: number }
type Signal = { type: string; data?: unknown; by?: string; status?: string };

const wait = (ms: number) => new Promise(done => setTimeout(done, ms));
const videoFor = (facing: 'user' | 'environment', exact = false): MediaTrackConstraints => ({ facingMode: exact ? { exact: facing } : { ideal: facing }, width: { ideal: 1280 }, height: { ideal: 720 } });

// The microphone, and the camera for a video call. The browser asks the person first; its refusal becomes plain words.
export async function getMedia(video: boolean, facing: 'user' | 'environment' = 'user'): Promise<MediaStream> {
 if (!navigator.mediaDevices?.getUserMedia) throw new Error('This browser cannot make calls here. Open the page over HTTPS in Chrome, Edge, Safari or Firefox.');
 const audio = { echoCancellation: true, noiseSuppression: true, autoGainControl: true };
 try { return await navigator.mediaDevices.getUserMedia({ audio, video: video ? videoFor(facing) : false }); }
 catch (e) {
  const name = (e as DOMException).name;
  if (name === 'NotAllowedError' || name === 'SecurityError') throw new Error(`Allow the ${video ? 'camera and microphone' : 'microphone'} for this site in the browser's address bar, then try again.`);
  if (name === 'NotReadableError' || name === 'AbortError') throw new Error('The camera or microphone is busy in another app. Close it and try again.');
  // No camera here (a desktop without one): the call goes on with sound alone.
  if (video) { try { return await navigator.mediaDevices.getUserMedia({ audio }); } catch { /* no microphone either */ } }
  throw new Error(video ? 'No camera or microphone was found on this device.' : 'No microphone was found on this device.');
 }
}

// A still of a video, saved as a JPEG: a customer keeps a photo of a piece they saw.
export function snapshot(video: HTMLVideoElement, name: string) {
 if (!video.videoWidth) return false;
 const canvas = Object.assign(document.createElement('canvas'), { width: video.videoWidth, height: video.videoHeight });
 canvas.getContext('2d')!.drawImage(video, 0, 0);
 canvas.toBlob(blob => {
  if (!blob) return;
  const a = Object.assign(document.createElement('a'), { href: URL.createObjectURL(blob), download: `${name}.jpg` });
  a.click(); setTimeout(() => URL.revokeObjectURL(a.href), 2000);
 }, 'image/jpeg', 0.92);
 return true;
}

// A product photo made small enough to send on the call (about 30 KB).
export async function thumbnail(url: string, size = 360): Promise<string> {
 const response = await fetch(url, { credentials: 'same-origin' });
 if (!response.ok) throw new Error('The photo could not be read');
 const bitmap = await createImageBitmap(await response.blob());
 const scale = Math.min(1, size / Math.max(bitmap.width, bitmap.height));
 const canvas = Object.assign(document.createElement('canvas'), { width: Math.round(bitmap.width * scale), height: Math.round(bitmap.height * scale) });
 const g = canvas.getContext('2d')!;
 g.fillStyle = '#fff'; g.fillRect(0, 0, canvas.width, canvas.height);
 g.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
 bitmap.close();
 return canvas.toDataURL('image/jpeg', 0.75);
}

export class CallSession {
 state = $state<CallState>('ringing');
 endedAs = $state<CallEnd | ''>('');
 error = $state('');
 local = $state<MediaStream | null>(null);
 remote = $state<MediaStream | null>(null);
 // Whether the other side sends picture at all (a voice caller does not), and whether their camera is on.
 remoteVideo = $state(false);
 peerMuted = $state(false);
 peerCamera = $state(true);
 muted = $state(false);
 camera = $state(false);
 facing = $state<'user' | 'environment'>('user');
 cameras = $state(0);
 torch = $state(false);
 canTorch = $state(false);
 zoom = $state(1);
 zoomRange = $state<{ min: number; max: number; step: number } | null>(null);
 answeredBy = $state('');
 liveAt = $state(0);
 chat = $state<ChatLine[]>([]);
 // The product the other side shows (shown), the one this side shows (showing), and products a customer asked to see.
 shown = $state<ShownProduct | null>(null);
 showing = $state<ShownProduct | null>(null);
 asks = $state<{ id: string; name: string }[]>([]);
 unread = $state(0);
 private pc: RTCPeerConnection | null = null;
 private channel: RTCDataChannel | null = null;
 private events: EventSource | null = null;
 private pending: RTCIceCandidateInit[] = [];
 private described = false;
 private restarted = false;
 private timers: ReturnType<typeof setTimeout>[] = [];
 private queue: Promise<void> = Promise.resolve();
 private offering: Promise<void> | null = null;
 private readonly leave = () => this.putDown();
 readonly join: CallJoin;
 private readonly onEnd?: (s: CallSession) => void;

 constructor(join: CallJoin, media: MediaStream, onEnd?: (s: CallSession) => void) {
  this.join = join;
  this.onEnd = onEnd;
  this.local = media;
  this.camera = media.getVideoTracks().length > 0;
  this.state = join.side === 'a' ? 'ringing' : 'connecting';
 }

 get side() { return this.join.side; }

 start() {
  addEventListener('pagehide', this.leave);
  this.tune();
  void navigator.mediaDevices.enumerateDevices().then(list => { this.cameras = list.filter(d => d.kind === 'videoinput').length; }).catch(() => {});
  // Nobody answered in a minute: the API calls it missed too.
  if (this.side === 'a') this.later(() => { if (this.state === 'ringing') void this.hangUp('missed'); }, 60000);
  this.listen();
 }

 private later(fn: () => void, ms: number) { this.timers.push(setTimeout(fn, ms)); }

 private listen() {
  const events = this.events = new EventSource(`/api/public/calls/${this.join.id}/events?key=${this.join.key}`);
  events.onopen = () => { if (this.side === 'b' && !this.pc?.remoteDescription) void this.ready(); };
  events.onmessage = e => {
   let m: Signal;
   try { m = JSON.parse(e.data); } catch { return; }
   if (m.type === 'ended') { this.finish((m.status as CallEnd) || 'ended'); return; }
   // One message at a time, in order: an answer never overtakes its offer.
   this.queue = this.queue.then(() => this.hear(m)).catch(err => this.fail(err));
  };
  // The browser retries a dropped stream by itself; a refused one (the call is over) closes it.
  events.onerror = () => { if (events.readyState === EventSource.CLOSED && this.state !== 'ended') this.finish(this.liveAt ? 'lost' : 'failed'); };
 }

 private async hear(m: Signal) {
  switch (m.type) {
   case 'answered': this.answeredBy = m.by ?? ''; if (this.state === 'ringing') this.state = 'connecting'; break;
   case 'ready': if (this.side === 'a') { if (this.state === 'ringing') this.state = 'connecting'; await this.offer(); } break;
   case 'offer': if (this.side === 'b') await this.answer(m.data as RTCSessionDescriptionInit); break;
   case 'answer': if (this.pc?.signalingState === 'have-local-offer') { await this.pc.setRemoteDescription(m.data as RTCSessionDescriptionInit); await this.flush(); } break;
   case 'ice': await this.addIce(m.data as RTCIceCandidateInit); break;
  }
 }

 private async signal(type: string, data?: unknown) {
  const reply = await pub<{ heard: boolean }>(`/calls/${this.join.id}/signal`, 'POST', { key: this.join.key, type, data });
  return !!reply.data?.heard;
 }
 // An offer or answer must arrive: sent again while the other side's page reconnects.
 private async deliver(type: string, data: unknown) {
  for (let i = 0; i < 10; i++) {
   if (this.state === 'ended') return;
   if (await this.signal(type, data).catch(() => false)) return;
   await wait(1500);
  }
  throw new Error('The other side could not be reached.');
 }
 // b says it listens, again every few seconds until an offer comes (a's page may have been reconnecting).
 private async ready() {
  for (let i = 0; i < 8 && this.state !== 'ended' && !this.pc?.remoteDescription; i++) {
   await this.signal('ready').catch(() => false);
   await wait(4000);
  }
 }

 private peer() {
  if (this.pc) return this.pc;
  const pc = this.pc = new RTCPeerConnection({ iceServers: this.join.ice });
  const local = this.local!;
  for (const track of local.getTracks()) pc.addTrack(track, local);
  // Sound only here: the other side may still show its camera (a product), so this side can receive picture.
  if (this.side === 'a' && !local.getVideoTracks().length) pc.addTransceiver('video', { direction: 'recvonly' });
  pc.ontrack = e => {
   const stream = e.streams[0] ?? this.remote ?? new MediaStream();
   if (!e.streams[0]) stream.addTrack(e.track);
   this.remote = stream;
   if (e.track.kind === 'video') { this.remoteVideo = true; e.track.onmute = () => { this.remoteVideo = false; }; e.track.onunmute = () => { this.remoteVideo = true; }; }
  };
  pc.onicecandidate = e => { if (e.candidate && this.described) void this.signal('ice', e.candidate.toJSON()).catch(() => {}); };
  pc.onconnectionstatechange = () => this.connection(pc.connectionState);
  pc.ondatachannel = e => this.use(e.channel);
  return pc;
 }

 private offer() { return this.offering ??= this.makeOffer().finally(() => { this.offering = null; }); }
 private async makeOffer() {
  const pc = this.peer();
  // Asked again before the answer came: the same offer goes again.
  if (pc.signalingState === 'have-local-offer' && pc.localDescription) { await this.deliver('offer', pc.localDescription.toJSON()); return; }
  if (pc.remoteDescription) return;
  if (!this.channel) this.use(pc.createDataChannel('show', { ordered: true }));
  await pc.setLocalDescription(await pc.createOffer());
  await this.gathered(pc);
  this.described = true;
  await this.deliver('offer', pc.localDescription!.toJSON());
 }

 private async answer(offer: RTCSessionDescriptionInit) {
  const pc = this.peer();
  if (pc.remoteDescription?.sdp === offer.sdp) {
   // The same offer again: its answer did not arrive.
   if (pc.signalingState === 'stable' && pc.localDescription) await this.deliver('answer', pc.localDescription.toJSON());
   return;
  }
  await pc.setRemoteDescription(offer);
  await this.flush();
  await pc.setLocalDescription(await pc.createAnswer());
  await this.gathered(pc);
  this.described = true;
  await this.deliver('answer', pc.localDescription!.toJSON());
 }

 // Waits until the browser found its ways to be reached (2.5 seconds at most), so the offer or answer carries them;
 // any found later go one by one as ice.
 private gathered(pc: RTCPeerConnection) {
  if (pc.iceGatheringState === 'complete') return Promise.resolve();
  return new Promise<void>(done => {
   const check = () => { if (pc.iceGatheringState === 'complete') finish(); };
   const finish = () => { pc.removeEventListener('icegatheringstatechange', check); clearTimeout(timer); done(); };
   const timer = setTimeout(finish, 2500);
   pc.addEventListener('icegatheringstatechange', check);
  });
 }

 private async addIce(candidate: RTCIceCandidateInit) {
  if (!this.pc?.remoteDescription) { this.pending.push(candidate); return; }
  await this.pc.addIceCandidate(candidate).catch(() => {});
 }
 private async flush() { const list = this.pending; this.pending = []; for (const c of list) await this.pc?.addIceCandidate(c).catch(() => {}); }

 private connection(s: RTCPeerConnectionState) {
  if (s === 'connected') { if (!this.liveAt) this.liveAt = Date.now(); this.state = 'live'; this.sendMedia(); this.tune(); return; }
  if (s !== 'disconnected' && s !== 'failed') return;
  if (this.state === 'live') this.state = 'reconnecting';
  // a tries once to find a new way through (an ICE restart); either side gives up after 20 seconds without one.
  if (s === 'failed' && this.side === 'a' && !this.restarted) { this.restarted = true; void this.restartIce(); }
  const pc = this.pc;
  this.later(() => { if (this.pc === pc && pc?.connectionState !== 'connected' && this.state !== 'ended') void this.hangUp(this.liveAt ? 'lost' : 'failed'); }, 20000);
 }
 private async restartIce() {
  const pc = this.pc;
  if (!pc) return;
  try { await pc.setLocalDescription(await pc.createOffer({ iceRestart: true })); await this.gathered(pc); await this.deliver('offer', pc.localDescription!.toJSON()); }
  catch { /* the 20-second check ends the call */ }
 }

 private use(channel: RTCDataChannel) {
  this.channel = channel;
  channel.onopen = () => { this.sendMedia(); if (this.showing) this.send({ t: 'show', product: this.showing }); };
  channel.onmessage = e => { try { this.note(JSON.parse(String(e.data))); } catch { /* not ours */ } };
 }
 // What the other side sent. Text shows as text; a photo only as a JPEG or PNG data URL.
 private note(n: CallNote) {
  if (n.t === 'chat' && typeof n.text === 'string') { this.chat.push({ mine: false, text: n.text.slice(0, 1000), at: Date.now() }); this.unread++; }
  else if (n.t === 'show' && n.product?.name) { const p = n.product; this.shown = { id: String(p.id), name: String(p.name).slice(0, 200), code: p.code && String(p.code).slice(0, 60), group: p.group && String(p.group).slice(0, 120), purity: p.purity && String(p.purity).slice(0, 60), weight: p.weight && String(p.weight).slice(0, 40), photo: typeof p.photo === 'string' && /^data:image\/(jpeg|png);base64,/.test(p.photo) ? p.photo : undefined }; }
  else if (n.t === 'ask' && n.id) this.asks = [...this.asks.filter(a => a.id !== n.id), { id: String(n.id), name: String(n.name).slice(0, 200) }];
  else if (n.t === 'media') { this.peerMuted = !!n.muted; this.peerCamera = !!n.camera; }
 }
 private send(n: CallNote) { if (this.channel?.readyState !== 'open') return false; this.channel.send(JSON.stringify(n)); return true; }
 private sendMedia() { this.send({ t: 'media', muted: this.muted, camera: this.camera }); }
 say(text: string) { text = text.trim().slice(0, 1000); if (text && this.send({ t: 'chat', text })) this.chat.push({ mine: true, text, at: Date.now() }); return !!text; }
 show(product: ShownProduct) { this.showing = product; this.asks = this.asks.filter(a => a.id !== product.id); return this.send({ t: 'show', product }); }
 ask(id: string, name: string) { return this.send({ t: 'ask', id, name }); }

 toggleMute() { this.muted = !this.muted; for (const t of this.local?.getAudioTracks() ?? []) t.enabled = !this.muted; this.sendMedia(); }
 toggleCamera() { if (!this.local?.getVideoTracks().length) return; this.camera = !this.camera; for (const t of this.local.getVideoTracks()) t.enabled = this.camera; this.sendMedia(); }
 // Front to back camera and back: the back camera shows products. Phones open one camera at a time, so the old one stops first.
 async flip() {
  const old = this.local?.getVideoTracks()[0];
  if (!old || !this.local) return;
  const facing = this.facing === 'user' ? 'environment' : 'user';
  old.stop();
  let track: MediaStreamTrack, turned = true;
  try { track = (await navigator.mediaDevices.getUserMedia({ video: videoFor(facing, true) })).getVideoTracks()[0]; }
  catch { turned = false; track = (await navigator.mediaDevices.getUserMedia({ video: videoFor(this.facing) })).getVideoTracks()[0]; }
  if (turned) this.facing = facing;
  track.enabled = this.camera;
  const sender = this.pc?.getSenders().find(s => s.track === old || s.track?.kind === 'video');
  await sender?.replaceTrack(track);
  this.local = new MediaStream([...this.local.getAudioTracks(), track]);
  this.tune();
 }
 // The back camera shows jewellery: fine detail matters more than smooth motion. Torch and zoom where the camera has them.
 private tune() {
  const track = this.local?.getVideoTracks()[0];
  if (!track) { this.canTorch = false; this.zoomRange = null; return; }
  track.contentHint = this.facing === 'environment' ? 'detail' : '';
  const caps = (track.getCapabilities?.() ?? {}) as MediaTrackCapabilities & { torch?: boolean; zoom?: { min: number; max: number; step: number } };
  this.canTorch = !!caps.torch; this.torch = false;
  this.zoomRange = caps.zoom && caps.zoom.max > caps.zoom.min ? { min: caps.zoom.min, max: caps.zoom.max, step: caps.zoom.step || 0.1 } : null;
  this.zoom = (track.getSettings() as MediaTrackSettings & { zoom?: number }).zoom ?? this.zoomRange?.min ?? 1;
 }
 async setTorch(on: boolean) {
  const track = this.local?.getVideoTracks()[0];
  try { await track?.applyConstraints({ advanced: [{ torch: on } as unknown as MediaTrackConstraintSet] }); this.torch = on; } catch { this.canTorch = false; }
 }
 async setZoom(zoom: number) {
  const track = this.local?.getVideoTracks()[0];
  try { await track?.applyConstraints({ advanced: [{ zoom } as unknown as MediaTrackConstraintSet] }); this.zoom = zoom; } catch { this.zoomRange = null; }
 }

 // Putting down: the API tells the other side; a ringing call put down by its caller is cancelled.
 async hangUp(as: CallEnd = 'ended') {
  if (this.state === 'ended') return;
  const was = this.state;
  this.finish(as === 'ended' && was === 'ringing' ? 'cancelled' : as);
  await pub(`/calls/${this.join.id}/end`, 'POST', { key: this.join.key }).catch(() => {});
 }
 // Closing the tab mid-call: the request outlives the page.
 private putDown() {
  if (this.state === 'ended') return;
  try { void fetch(`/api/public/calls/${this.join.id}/end`, { method: 'POST', keepalive: true, headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ key: this.join.key }) }); } catch { /* the API sweeps it later */ }
  this.finish('ended');
 }
 private fail(err: unknown) { this.error = (err as Error)?.message || 'The call failed.'; void this.hangUp(this.liveAt ? 'lost' : 'failed'); }

 finish(as: CallEnd) {
  if (this.state === 'ended') return;
  this.endedAs = as;
  this.state = 'ended';
  removeEventListener('pagehide', this.leave);
  for (const t of this.timers) clearTimeout(t);
  this.events?.close(); this.events = null;
  try { this.channel?.close(); } catch { /* closed */ }
  this.pc?.close(); this.pc = null;
  for (const t of this.local?.getTracks() ?? []) t.stop();
  this.onEnd?.(this);
 }
}

// The words for how a call ended, from the side that sees them.
export const endWords = (s: CallSession) => ({
 ended: 'Call ended', cancelled: 'Call cancelled', lost: 'The connection was lost',
 missed: s.side === 'a' ? 'Nobody answered' : 'Missed call', declined: s.side === 'a' ? 'The call was declined' : 'Call declined',
 failed: 'Could not connect. A network on one side blocks calls; try Wi-Fi or mobile data.',
 '': '',
})[s.endedAs];
