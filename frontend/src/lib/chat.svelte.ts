import { api, sendFile, shrinkImage, thumbImage, type Reply } from './api';
import type { BusinessCard, PostKind } from './posts.svelte';
// Messages between businesses on AnnexOne (backend chat.go), as Instagram's direct messages: text with emoji, photos, posts and
// reels sent on, replies, one reaction from each side, and unsending. Both businesses' open pages hear of each change (the live
// area "chat"), and the menu shows how many conversations wait unread.

export interface SharedPost { id: string; kind: PostKind; tid: string; company: string; logo?: string; caption?: string; thumb: boolean; video: boolean; gone?: boolean; private?: boolean; expired?: boolean }
export interface Message {
 id: string; from: string; byName?: string; kind: 'text' | 'photo' | 'post' | 'file'; fileName?: string; text: string; photo?: boolean; mine: boolean; at: string; unsent?: boolean;
 shared?: SharedPost; replyTo?: string; reply?: { id: string; mine: boolean; text: string }; reactions?: Record<string, string>;
}
export interface ChatSummary { with: BusinessCard; last?: Message; at: string; unread: number }
export interface Conversation { with: BusinessCard; messages: Message[]; next: string; seenAt?: string; canWrite: boolean; reactions: string[] }

export const chatUnread = $state({ chats: 0 });
export async function loadUnread() { try { chatUnread.chats = (await api<Reply<{ chats: number }>>('/chat/unread')).data.chats; } catch { /* the badge waits for the next change */ } }

export const listChats = () => api<Reply<ChatSummary[]>>('/chat').then(r => r.data);
export const getConversation = (tid: string, before?: string) => api<Reply<Conversation>>(`/chat/with/${tid}${before ? `?before=${encodeURIComponent(before)}` : ''}`).then(r => r.data);
export const sendText = (tid: string, text: string, replyTo?: string, post?: string) => api<Reply<Message>>(`/chat/with/${tid}`, 'POST', { text, replyTo, post });
export async function sendPhoto(tid: string, file: File, text: string, replyTo?: string) {
 const photo = await shrinkImage(file);
 const form = new FormData();
 form.append('file', photo, 'photo.jpg');
 form.append('thumb', await thumbImage(photo), 'photo.thumb.jpg');
 form.set('text', text);
 if (replyTo) form.set('replyTo', replyTo);
 return sendFile<Reply<Message>>(`/chat/with/${tid}/photo`, form, () => {});
}
// A PDF (a bill, a statement) in the conversation, with an optional message (backend sendfile.go).
export function sendDocument(tid: string, pdf: Blob, name: string, text = '') {
 const form = new FormData();
 form.append('file', pdf, name);
 form.set('text', text);
 return sendFile<Reply<Message>>(`/chat/with/${tid}/file`, form, () => {});
}
export const fileSrc = (m: Message) => `/api/chat/messages/${m.id}/media`;
export const markRead = (tid: string) => api(`/chat/with/${tid}/read`, 'POST').catch(() => {});
export const react = (id: string, emoji: string) => api(`/chat/messages/${id}/react`, 'POST', { emoji });
export const unsend = (id: string) => api<Reply>(`/chat/messages/${id}`, 'DELETE');
export const photoSrc = (m: Message, small = false) => `/api/chat/messages/${m.id}/media${small ? '?size=thumb' : ''}`;

// A message as the list shows it: "You: …", a photo, a post sent on.
export function preview(m?: Message) {
 if (!m) return '';
 if (m.unsent) return m.mine ? 'You unsent a message' : 'A message was unsent';
 const what = m.text || (m.kind === 'file' ? `📄 ${m.fileName || 'PDF'}` : m.kind === 'photo' ? '📷 Photo' : m.kind === 'post' ? (m.shared?.kind === 'reel' ? '🎬 Reel' : '🖼\ufe0f Post') : '');
 return (m.mine ? 'You: ' : '') + what;
}
// Only emoji (up to six), shown large as Instagram does.
const emojiOnly = /^(?:\p{Extended_Pictographic}|\p{Emoji_Modifier}|[\u{1F1E6}-\u{1F1FF}]|\u200d|\ufe0f|\s)+$/u;
export const bigEmoji = (text: string) => !!text && emojiOnly.test(text) && [...new Intl.Segmenter().segment(text.replace(/\s/g, ''))].length <= 6;
