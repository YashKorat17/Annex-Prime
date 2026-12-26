<script lang="ts">
 import { onMount } from 'svelte';
 import { toast } from 'svelte-sonner';
 import Combobox from './Combobox.svelte';
 import { api, type Reply } from '$lib/api';
 import type { StorageItem, StorageList } from '$lib/storage';
 // The folder an upload goes in, picked from all those the person may add to, with the folders above each in its name. home is the place
 // outside them: Storage's Home (''), or the CAD Designer's own folder (cad), blank there for who was given only some folders of it.
 // closed answers whether what goes there is private because the folder, or one above it, is, and name is that of the one chosen.
 // without: folders being moved, which go neither into themselves nor into a folder inside them.
 let {cad=false,home='',homeClosed=false,value=$bindable(''),closed=$bindable(false),name=$bindable(''),without=[]}:{cad?:boolean;name?:string;without?:string[];home?:string;homeClosed?:boolean;value?:string;closed?:boolean}=$props();
 const top='home';
 let folders=$state.raw<StorageItem[]>([]);
 onMount(()=>{api<Reply<StorageList>>(`/storage?state=folders${cad?'&parent=cad&within=cad':''}`).then(r=>{folders=r.data.items}).catch(e=>toast.error((e as Error).message))});
 let byId=$derived(new Map(folders.map(f=>[f.id,f])));
 function trail(f:StorageItem){const out=[f];for(let p=f.parentId?byId.get(f.parentId):undefined;p&&out.length<30;p=p.parentId?byId.get(p.parentId):undefined)out.unshift(p);return out}
 const shut=(f:StorageItem)=>homeClosed||trail(f).some(x=>x.private);
 let options=$derived([...(home||!cad?[{value:top,label:cad?'All designs':'Home',hint:'In no folder',text:'home all designs no folder'}]:[]),
  ...folders.filter(f=>f.canChange&&!trail(f).some(x=>without.includes(x.id))).map(f=>{const label=trail(f).map(x=>x.name).join(' / ');return {value:f.id,label,hint:shut(f)?'Private':undefined,text:label}}).sort((a,b)=>a.label.localeCompare(b.label))]);
 $effect(()=>{const f=byId.get(value);closed=f?shut(f):homeClosed;name=f?.name??(cad?'All designs':'Home')});
</script>

<div class="grid gap-1.5" translate="no"><span class="label" translate="yes">Folder</span><Combobox label="Folder" placeholder="Search a folder" {options} bind:value={()=>value===home?top:value,v=>{if(v)value=v===top?home:v}}/></div>
