<script lang="ts">
 import { shot, type ShotName } from './screens';
 // A screenshot of AnnexOne on a phone, in a phone's frame.
 let { name, alt, eager = false, sizes = '230px', class: cls = '' }: { name: ShotName; alt: string; eager?: boolean; sizes?: string; class?: string } = $props();
 let img = $derived(shot(name));
</script>

<div class={['overflow-hidden rounded-[18%/8.5%] border-[5px] border-neutral-900 bg-neutral-900 shadow-[0_40px_80px_-24px_rgba(0,0,0,.6)] sm:border-[8px]', cls]}>
 <img src={img.src} srcset={img.srcset} {sizes} {alt} width="390" height="844" loading={eager ? 'eager' : 'lazy'} decoding="async" class="block h-auto w-full rounded-[15%/7%]"/>
</div>
