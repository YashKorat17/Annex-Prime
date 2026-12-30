// Sounds the browser makes itself, so no sound file ships. A browser lets a page make sound only after a tap on it, which any
// earlier click gives.
let audio: AudioContext | null = null;

// A short beep for a scan: a high one when the code was found (ok), a low buzz when it was not; a short buzz on phones too.
export function beep(ok = true) {
 try { audio ??= new AudioContext(); } catch { return; }
 const ctx = audio;
 void ctx.resume().catch(() => {});
 const at = ctx.currentTime + 0.01, length = ok ? 0.12 : 0.3;
 const osc = ctx.createOscillator(), gain = ctx.createGain();
 osc.type = ok ? 'sine' : 'square';
 osc.frequency.value = ok ? 1760 : 220;
 gain.gain.setValueAtTime(0, at);
 gain.gain.linearRampToValueAtTime(ok ? 0.25 : 0.12, at + 0.01);
 gain.gain.setValueAtTime(ok ? 0.25 : 0.12, at + length - 0.03);
 gain.gain.linearRampToValueAtTime(0, at + length);
 osc.connect(gain).connect(ctx.destination);
 osc.start(at); osc.stop(at + length);
 navigator.vibrate?.(ok ? 60 : [80, 60, 80]);
}
