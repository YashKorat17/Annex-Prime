import { api, type Reply } from './api';
// The device key behind every M-Pin (the API's mpin.go): an ECDSA P-256 key pair this browser makes once and keeps in IndexedDB,
// its private half not exportable, so no script can copy it out and no other browser has it. Each M-Pin use signs a one-time
// challenge from the API with it, so an M-Pin, a copied cookie or a replayed request is no use anywhere else.
const dbName = 'annexprime-device', store = 'keys', slot = 'mpin';
export type PinPurpose = 'signin' | 'switch' | 'save';
// The browser can keep a device key: IndexedDB and WebCrypto, which only a secure page (HTTPS or localhost) has.
export const keyReady = () => typeof indexedDB !== 'undefined' && !!globalThis.crypto?.subtle && globalThis.isSecureContext !== false;
function open(): Promise<IDBDatabase> {
 return new Promise((done, failed) => { const r = indexedDB.open(dbName, 1); r.onupgradeneeded = () => r.result.createObjectStore(store); r.onsuccess = () => done(r.result); r.onerror = () => failed(r.error); });
}
async function read(): Promise<CryptoKeyPair | undefined> {
 const db = await open();
 try { return await new Promise((done, failed) => { const r = db.transaction(store).objectStore(store).get(slot); r.onsuccess = () => done(r.result as CryptoKeyPair | undefined); r.onerror = () => failed(r.error); }); }
 finally { db.close(); }
}
async function write(pair: CryptoKeyPair) {
 const db = await open();
 try { await new Promise<void>((done, failed) => { const t = db.transaction(store, 'readwrite'); t.objectStore(store).put(pair, slot); t.oncomplete = () => done(); t.onerror = () => failed(t.error); }); }
 finally { db.close(); }
}
const lost = () => Object.assign(new Error('This browser no longer holds its device key, so its M-Pins cannot be used. Sign in with your password and add the companies again under Settings → Devices.'), { status: 410 });
// This browser's key pair; make: create one when there is none (saving an M-Pin), else undefined.
export async function deviceKey(make = false): Promise<CryptoKeyPair | undefined> {
 if (!keyReady()) throw new Error('M-Pins need a secure connection (HTTPS) and a browser that keeps keys. Open the app over HTTPS.');
 const pair = await read();
 if (pair || !make) return pair;
 const made = await crypto.subtle.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, false, ['sign', 'verify']);
 await write(made);
 return made;
}
const base64 = (buffer: ArrayBuffer) => { let s = ''; for (const b of new Uint8Array(buffer)) s += String.fromCharCode(b); return btoa(s); };
// The public half as the API keeps it: SPKI in base64.
export async function publicKey(pair: CryptoKeyPair) { return base64(await crypto.subtle.exportKey('spki', pair.publicKey)); }
// A signed one-time challenge for one M-Pin use: purpose, and the company (or the companies, joined by commas, an M-Pin is saved for).
export async function prove(purpose: PinPurpose, subject: string): Promise<{ nonce: string; sig: string }> {
 const pair = await deviceKey(purpose === 'save');
 if (!pair) throw lost();
 const { data } = await api<Reply<{ nonce: string }>>('/auth/mpin/challenge', 'POST', {});
 const sig = await crypto.subtle.sign({ name: 'ECDSA', hash: 'SHA-256' }, pair.privateKey, new TextEncoder().encode(`annexprime-mpin|${purpose}|${data.nonce}|${subject}`));
 return { nonce: data.nonce, sig: base64(sig) };
}
// A new M-Pin's problem, as the API judges it: 6 digits, not a run (111111, 123456), not a repeat (121212, 123123), not among the
// most guessed. Blank: fine.
const common = new Set('112233 159753 147258 258369 369258 789456 456123 123321 112211 100200 102030 147852 159357 963852 741852 852963 135790 246810 123654 147369 159951 951753 753951 110011 001122 998877 778899 123789 987123 142536 102938 192837 999000 000999 123000 000123 111222 222111 101101 696969 131313 520520 007007 786786'.split(' '));
export function pinProblem(pin: string) {
 if (!/^[0-9]{6}$/.test(pin)) return 'The M-Pin must be 6 digits.';
 let same = true, up = true, down = true;
 for (let i = 1; i < 6; i++) { const d = pin.charCodeAt(i) - pin.charCodeAt(i - 1); same &&= d === 0; up &&= d === 1 || d === -9; down &&= d === -1 || d === 9; }
 if (same || up || down) return 'Choose an M-Pin that is not a run like 111111 or 123456.';
 if (pin === pin.slice(0, 2).repeat(3) || pin === pin.slice(0, 3).repeat(2)) return 'Choose an M-Pin that is not a repeat like 121212 or 123123.';
 if (common.has(pin)) return 'That M-Pin is among the most guessed; choose another.';
 return '';
}
export const pinLength = 6;
