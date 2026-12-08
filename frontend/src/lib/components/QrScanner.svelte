 <script lang="ts">
 import type { BarcodeDetector as Detector } from 'barcode-detector/ponyfill';
 // Reads a QR label or a product's barcode (EAN, UPC, Code 128, Code 39…) with the device camera. Browsers only allow the camera
 // on HTTPS pages or localhost. continuous keeps reading after a scan (the Scanner page); the same code again counts after 2.5 s.
 let { onscan, continuous = false }: { onscan: (text: string) => void; continuous?: boolean } = $props();
 let video=$state<HTMLVideoElement>();let error=$state('');let restartTick=$state(0);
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
  void restartTick;
  if(!video)return;
  const el=video;let stream:MediaStream|undefined;let timer=0;let stopped=false;let starting=false;
  const stop=()=>{clearTimeout(timer);timer=0;if(stream){stream.getTracks().forEach(t=>t.stop());stream=undefined}el.srcObject=null};
  const live=()=>!!stream?.getVideoTracks().some(t=>t.readyState==='live');
  const start=async()=>{
   if(stopped||starting||document.hidden)return;
   starting=true;error='';stop();
   try{
    if(!navigator.mediaDevices?.getUserMedia)throw new Error(`This page is not secure, so the browser blocks the camera. Open https://${location.host} instead (scripts/Start.ps1 serves it).`);
    stream=await navigator.mediaDevices.getUserMedia({video:{facingMode:{ideal:'environment'},width:{ideal:1280}},audio:false});
    if(stopped||document.hidden){stop();return}
    for(const track of stream.getVideoTracks()){
     track.onended=()=>{if(!stopped&&document.visibilityState==='visible')void start()};
    }
    el.srcObject=stream;
    await el.play().catch(()=>{/* autoplay retry on metadata */});
    if(!el.videoWidth){
     await new Promise<void>(res=>{const done=()=>res();el.addEventListener('loadedmetadata',done,{once:true});setTimeout(done,1200)});
     if(el.paused)await el.play().catch(()=>{});
    }
    const read=await detector();
    const canvas=document.createElement('canvas');let last='';let lastAt=0;const ctx=canvas.getContext('2d',{willReadFrequently:true})!;
    const tick=async()=>{
     if(stopped||document.hidden)return;
     if(el.videoWidth&&el.readyState>=2){
      const scale=Math.min(1,1280/Math.max(el.videoWidth,el.videoHeight));canvas.width=Math.round(el.videoWidth*scale);canvas.height=Math.round(el.videoHeight*scale);ctx.drawImage(el,0,0,canvas.width,canvas.height);
      const text=(await read.detect(canvas))[0]?.rawValue.trim();
      if(text&&(text!==last||Date.now()-lastAt>2500)){last=text;lastAt=Date.now();navigator.vibrate?.(60);onscan(text);if(!continuous){stop();return}}
     }
     if(!stopped&&!document.hidden)timer=window.setTimeout(loop,150);
    };
    const loop=()=>void tick().catch(e=>{if(!stopped)error=`The scanner could not start reading: ${(e as Error).message}`});
    loop();
   }catch(e){if(!stopped)error=reason(e)}finally{starting=false}
  };
  const onVis=()=>{if(document.visibilityState==='hidden')stop();else if(!live())void start()};
  const onShow=()=>{if(!live())void start()};
  document.addEventListener('visibilitychange',onVis);
  window.addEventListener('pageshow',onShow);
  window.addEventListener('focus',onShow);
  void start();
  return()=>{stopped=true;document.removeEventListener('visibilitychange',onVis);window.removeEventListener('pageshow',onShow);window.removeEventListener('focus',onShow);stop()};
 });
</script>
{#if error}<div class="grid gap-2"><p class="text-destructive" role="alert">{error}</p><button type="button" class="justify-self-start rounded-md border px-3 py-1.5 text-sm hover:bg-muted" onclick={()=>restartTick++}>Retry camera</button></div>
{:else}<video bind:this={video} class="aspect-square w-full rounded-md bg-black object-cover" autoplay muted playsinline aria-label="Camera preview"></video><div class="flex items-center justify-between gap-2"><p class="label">Point the camera at a QR code or a barcode.</p><button type="button" class="label underline hover:text-foreground" onclick={()=>restartTick++}>Restart camera</button></div>{/if}
