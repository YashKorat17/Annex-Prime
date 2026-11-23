// Ring tones the browser makes itself, so no sound file ships: in, a call coming in (and a buzz on phones); out, the caller
// hearing it ring. Each returns the function that stops it. A browser lets a page make sound only after a tap on it, which
// answering, calling or any earlier click gives.
let audio: AudioContext | null = null;

export function tone(kind: 'in' | 'out'): () => void {
 try { audio ??= new AudioContext(); } catch { return () => {}; }
 const ctx = audio;
 void ctx.resume().catch(() => {});
 let stopped = false, timer: ReturnType<typeof setTimeout> | undefined;
 const beep = (at: number, length: number) => {
  for (const hz of [440, 480]) {
   const osc = ctx.createOscillator(), gain = ctx.createGain();
   osc.frequency.value = hz;
   gain.gain.setValueAtTime(0, at);
   gain.gain.linearRampToValueAtTime(0.07, at + 0.03);
   gain.gain.setValueAtTime(0.07, at + length - 0.05);
   gain.gain.linearRampToValueAtTime(0, at + length);
   osc.connect(gain).connect(ctx.destination);
   osc.start(at); osc.stop(at + length);
  }
 };
 const cycle = () => {
  if (stopped) return;
  const at = ctx.currentTime + 0.02;
  if (kind === 'in') { beep(at, 0.4); beep(at + 0.6, 0.4); navigator.vibrate?.([400, 200, 400]); timer = setTimeout(cycle, 3000); }
  else { beep(at, 1.5); timer = setTimeout(cycle, 4500); }
 };
 cycle();
 return () => { stopped = true; clearTimeout(timer); navigator.vibrate?.(0); };
}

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
