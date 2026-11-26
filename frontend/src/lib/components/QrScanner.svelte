<script lang="ts">
 import type { BarcodeDetector as Detector } from 'barcode-detector/ponyfill';
 // Reads a QR label or a product's barcode (EAN, UPC, Code 128, Code 39…) with the device camera. Browsers only allow the camera
 // on HTTPS pages or localhost. continuous keeps reading after a scan (the Scanner page); the same code again counts after 2.5 s.
 let { onscan, continuous = false }: { onscan: (text: string) => void; continuous?: boolean } = $props();
 let video=$state<HTMLVideoElement>();let error=$state('');
 const reason=(e:unknown)=>{const name=(e as DOMException).name;return name==='NotAllowedError'?'Camera access was blocked. Allow the camera for this site in the browser settings, then try again.':name==='NotFoundError'||name==='OverconstrainedError'?'No camera was found on this device.':(e as Error).message};
 const formats=['qr_code','ean_13','ean_8','upc_a','upc_e','code_128','code_39','code_93','codabar','itf','data_matrix'] as const;
 // The browser's own BarcodeDetector where it reads QR codes (Chrome on Android, macOS), else the same API from zxing-wasm,
 // its .wasm served by this app (never a CDN).
 async function detector():Promise<Detector>{
  const native=(globalThis as unknown as {BarcodeDetector?:typeof Detector}).BarcodeDetector;
  if(native){const have=await native.getSupportedFormats().catch(()=>[] as string[]);const use=formats.filter(f=>have.includes(f));if(use.includes('qr_code'))return new native({formats:use})}
  const [{BarcodeDetector,prepareZXingModule},{default:wasm}]=await Promise.all([import('barcode-detector/ponyfill'),import('zxing-wasm/reader/zxing_reader.wasm?url')]);
  prepareZXingModule({overrides:{locateFile:(path:string,prefix:string)=>path.endsWith('.wasm')?wasm:prefix+path}});
  return new BarcodeDetector({formats:[...formats]});
 }
 $effect(()=>{
  if(!video)return;
  const el=video;let stream:MediaStream|undefined;let timer=0;let stopped=false;
  (async()=>{
   if(!navigator.mediaDevices?.getUserMedia)throw new Error(`This page is not secure, so the browser blocks the camera. Open https://${location.host} instead (scripts/Start.ps1 serves it).`);
   stream=await navigator.mediaDevices.getUserMedia({video:{facingMode:'environment',width:{ideal:1280}},audio:false});
   if(stopped){stream.getTracks().forEach(t=>t.stop());return}
   el.srcObject=stream;await el.play();
   const read=await detector();
   const canvas=document.createElement('canvas');let last='';let lastAt=0;const ctx=canvas.getContext('2d',{willReadFrequently:true})!;
   // ponytail: decodes ~6 frames a second in the main thread; move decoding to a worker if older phones lag.
   const tick=async()=>{
    if(stopped)return;
    if(el.videoWidth){
     // A barcode's thin bars need more pixels than a QR code: frames are read up to 1280 wide.
     const scale=Math.min(1,1280/Math.max(el.videoWidth,el.videoHeight));canvas.width=Math.round(el.videoWidth*scale);canvas.height=Math.round(el.videoHeight*scale);ctx.drawImage(el,0,0,canvas.width,canvas.height);
     // A decoder that cannot run (blocked or failed to load) says so, rather than scanning nothing in silence.
     const text=(await read.detect(canvas))[0]?.rawValue.trim();
     if(text&&(text!==last||Date.now()-lastAt>2500)){last=text;lastAt=Date.now();navigator.vibrate?.(60);onscan(text);if(!continuous)return}
    }
    if(!stopped)timer=window.setTimeout(loop,150);
   };
   const loop=()=>void tick().catch(e=>{if(!stopped)error=`The scanner could not start reading: ${(e as Error).message}`});
   loop();
  })().catch(e=>error=reason(e));
  return()=>{stopped=true;clearTimeout(timer);stream?.getTracks().forEach(t=>t.stop())};
 });
</script>
{#if error}<p class="text-destructive" role="alert">{error}</p>
{:else}<video bind:this={video} class="aspect-square w-full rounded-md bg-black object-cover" muted playsinline aria-label="Camera preview"></video><p class="label">Point the camera at a QR code or a barcode.</p>{/if}
