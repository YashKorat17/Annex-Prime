<script lang="ts">
 // Reads a QR label with the device camera. Browsers only allow the camera on HTTPS pages or localhost.
 // continuous keeps reading after a scan (the Scanner page); the same code again counts after 2.5 s.
 let { onscan, continuous = false }: { onscan: (text: string) => void; continuous?: boolean } = $props();
 let video=$state<HTMLVideoElement>();let error=$state('');
 const reason=(e:unknown)=>{const name=(e as DOMException).name;return name==='NotAllowedError'?'Camera access was blocked. Allow the camera for this site in the browser settings, then try again.':name==='NotFoundError'||name==='OverconstrainedError'?'No camera was found on this device.':(e as Error).message};
 $effect(()=>{
  if(!video)return;
  const el=video;let stream:MediaStream|undefined;let timer=0;let stopped=false;
  (async()=>{
   if(!navigator.mediaDevices?.getUserMedia)throw new Error(`This page is not secure, so the browser blocks the camera. Open https://${location.host} instead (scripts/Start.ps1 serves it).`);
   stream=await navigator.mediaDevices.getUserMedia({video:{facingMode:'environment',width:{ideal:1280}},audio:false});
   if(stopped){stream.getTracks().forEach(t=>t.stop());return}
   el.srcObject=stream;await el.play();
   const {default:jsQR}=await import('jsqr');
   const canvas=document.createElement('canvas');let last='';let lastAt=0;const ctx=canvas.getContext('2d',{willReadFrequently:true})!;
   // ponytail: decodes ~7 frames a second in the main thread; move jsQR to a worker if older phones lag.
   const tick=()=>{
    if(stopped)return;
    if(el.videoWidth){const scale=Math.min(1,720/Math.max(el.videoWidth,el.videoHeight));canvas.width=Math.round(el.videoWidth*scale);canvas.height=Math.round(el.videoHeight*scale);ctx.drawImage(el,0,0,canvas.width,canvas.height);const text=jsQR(ctx.getImageData(0,0,canvas.width,canvas.height).data,canvas.width,canvas.height,{inversionAttempts:'dontInvert'})?.data.trim();if(text&&(text!==last||Date.now()-lastAt>2500)){last=text;lastAt=Date.now();navigator.vibrate?.(60);onscan(text);if(!continuous)return}}
    timer=window.setTimeout(tick,150);
   };
   tick();
  })().catch(e=>error=reason(e));
  return()=>{stopped=true;clearTimeout(timer);stream?.getTracks().forEach(t=>t.stop())};
 });
</script>
{#if error}<p class="text-destructive" role="alert">{error}</p>
{:else}<video bind:this={video} class="aspect-square w-full rounded-md bg-black object-cover" muted playsinline aria-label="Camera preview"></video><p class="label">Point the camera at a QR label.</p>{/if}
