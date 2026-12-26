<script lang="ts">
 import { Download, Link as LinkIcon, Lock, Users } from '@lucide/svelte';
 import { Badge } from '$lib/components/ui/badge';
 import { openLinks, type StorageItem } from '$lib/storage';
 import { dateLabel } from '$lib/types';
 // What a file or folder of Storage wants known at a glance: private, downloaded, how many links to it work, how many people are named
 // on it, whether it can be taken once only. short: a tile has room for the icon and the number alone, and says the rest when pointed at.
 let {item,short=false}:{item:StorageItem;short?:boolean}=$props();
 let links=$derived(openLinks(item)),people=$derived(item.access?.length??0);
 let marks=$derived([
  item.private&&{Icon:Lock,text:'Private',n:0,title:'Private'},
  !!item.downloadedAt&&{Icon:Download,text:'Downloaded',n:0,title:`Downloaded by ${item.downloadedBy} · ${dateLabel(item.downloadedAt)}`},
  links>0&&{Icon:LinkIcon,text:`${links} ${links===1?'link':'links'}`,n:links,title:`${links} ${links===1?'link':'links'}`},
  people>0&&{Icon:Users,text:`${people} ${people===1?'person':'people'}`,n:people,title:`${people} ${people===1?'person':'people'}`},
 ].filter(m=>!!m));
</script>

{#each marks as m (m.text)}<Badge variant="outline" class={short?'border-transparent bg-white/90 px-1.5 text-black shadow-sm':''} title={m.title}><m.Icon/>{#if short}{#if m.n}<span aria-hidden="true" class="tabular-nums">{m.n}</span>{/if}<span class="sr-only">{m.text}</span>{:else}{m.text}{/if}</Badge>{/each}
{#if item.oneTime}<Badge variant="secondary">Download once</Badge>{/if}
