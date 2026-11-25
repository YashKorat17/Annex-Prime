<script lang="ts">
 import { BadgeCheck } from '@lucide/svelte';
 // The AnnexMart verified badge beside a business's name (given by AnnexOne's root account).
 let {size=16,class:cls=''}:{size?:number;class?:string}=$props();
</script>
<span class={['inline-flex shrink-0 text-sky-600',cls]} title="Verified business on AnnexMart" aria-label="Verified"><BadgeCheck style={`width:${size}px;height:${size}px`} class="fill-sky-600 text-white"/></span>
