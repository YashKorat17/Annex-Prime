// The sign-in risk check's proof of work (the API's risk.go): a nonce whose SHA-256 of salt + nonce starts with `bits` zero bits.
// salt + nonce fit in one SHA-256 block and only the hash's first word is needed (bits stays under 32), so a phone finds one in a
// fraction of a second; the loop yields now and then so the page stays responsive meanwhile.
const K = new Uint32Array([
 0x428a2f98,0x71374491,0xb5c0fbcf,0xe9b5dba5,0x3956c25b,0x59f111f1,0x923f82a4,0xab1c5ed5,0xd807aa98,0x12835b01,0x243185be,0x550c7dc3,0x72be5d74,0x80deb1fe,0x9bdc06a7,0xc19bf174,
 0xe49b69c1,0xefbe4786,0x0fc19dc6,0x240ca1cc,0x2de92c6f,0x4a7484aa,0x5cb0a9dc,0x76f988da,0x983e5152,0xa831c66d,0xb00327c8,0xbf597fc7,0xc6e00bf3,0xd5a79147,0x06ca6351,0x14292967,
 0x27b70a85,0x2e1b2138,0x4d2c6dfc,0x53380d13,0x650a7354,0x766a0abb,0x81c2c92e,0x92722c85,0xa2bfe8a1,0xa81a664b,0xc24b8b70,0xc76c51a3,0xd192e819,0xd6990624,0xf40e3585,0x106aa070,
 0x19a4c116,0x1e376c08,0x2748774c,0x34b0bcb5,0x391c0cb3,0x4ed8aa4a,0x5b9cca4f,0x682e6ff3,0x748f82ee,0x78a5636f,0x84c87814,0x8cc70208,0x90befffa,0xa4506ceb,0xbef9a3f7,0xc67178f2,
]);
const W = new Uint32Array(64), block = new Uint8Array(64);

// The first 32 bits of SHA-256 of a message of under 56 bytes.
export function firstWord(message: Uint8Array): number {
 block.fill(0); block.set(message); block[message.length] = 0x80;
 const bitLength = message.length * 8; block[62] = bitLength >>> 8; block[63] = bitLength & 0xff;
 for (let i = 0; i < 16; i++) W[i] = (block[i * 4] << 24) | (block[i * 4 + 1] << 16) | (block[i * 4 + 2] << 8) | block[i * 4 + 3];
 for (let i = 16; i < 64; i++) {
  const x = W[i - 15], y = W[i - 2];
  W[i] = (W[i - 16] + (((x >>> 7) | (x << 25)) ^ ((x >>> 18) | (x << 14)) ^ (x >>> 3)) + W[i - 7] + (((y >>> 17) | (y << 15)) ^ ((y >>> 19) | (y << 13)) ^ (y >>> 10))) | 0;
 }
 let a = 0x6a09e667, b = 0xbb67ae85, c = 0x3c6ef372, d = 0xa54ff53a, e = 0x510e527f, f = 0x9b05688c, g = 0x1f83d9ab, h = 0x5be0cd19;
 for (let i = 0; i < 64; i++) {
  const t1 = (h + (((e >>> 6) | (e << 26)) ^ ((e >>> 11) | (e << 21)) ^ ((e >>> 25) | (e << 7))) + ((e & f) ^ (~e & g)) + K[i] + W[i]) | 0;
  const t2 = ((((a >>> 2) | (a << 30)) ^ ((a >>> 13) | (a << 19)) ^ ((a >>> 22) | (a << 10))) + ((a & b) ^ (a & c) ^ (b & c))) | 0;
  h = g; g = f; f = e; e = (d + t1) | 0; d = c; c = b; b = a; a = (t1 + t2) | 0;
 }
 return (0x6a09e667 + a) >>> 0;
}

export async function solveProof(salt: string, bits: number): Promise<string> {
 const need = (0xffffffff << (32 - Math.min(31, Math.max(1, bits)))) >>> 0;
 const prefix = new TextEncoder().encode(salt), message = new Uint8Array(prefix.length + 20);
 message.set(prefix);
 for (let n = 0; n < 2 ** 31; n++) {
  if (n && n % 25000 === 0) await new Promise(done => setTimeout(done));
  const nonce = String(n);
  for (let i = 0; i < nonce.length; i++) message[prefix.length + i] = nonce.charCodeAt(i);
  if ((firstWord(message.subarray(0, prefix.length + nonce.length)) & need) === 0) return nonce;
 }
 throw new Error('The safety check could not be solved. Reload the page and try again.');
}
