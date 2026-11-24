<script lang="ts">
 import * as Tabs from '$lib/components/ui/tabs';
 import { ScrollArea } from '$lib/components/ui/scroll-area';
 // Emoji for a message, by group (shadcn Tabs), with the ones used lately first (kept on this device). pick adds one where the cursor is.
 let {pick}:{pick:(emoji:string)=>void}=$props();
 const groups:[string,string,string][]=[
  ['Recent','🕘',''],
  ['Smileys','😀','😀 😃 😄 😁 😆 😅 🤣 😂 🙂 🙃 😉 😊 😇 🥰 😍 🤩 😘 😗 😚 😙 😋 😛 😜 🤪 😝 🤑 🤗 🤭 🤫 🤔 🤐 🤨 😐 😑 😶 😏 😒 🙄 😬 😌 😔 😪 🤤 😴 😷 🤒 🤕 🤢 🥵 🥶 🥴 😵 🤯 🤠 🥳 😎 🤓 🧐 😕 😟 🙁 😮 😯 😲 😳 🥺 😦 😧 😨 😰 😥 😢 😭 😱 😖 😣 😞 😓 😩 😫 🥱 😤 😡 😠 🤬'],
  ['Gestures','👍','👍 👎 👌 🤌 🤏 ✌️ 🤞 🤟 🤘 🤙 👈 👉 👆 👇 ☝️ ✋ 🤚 🖐️ 🖖 👋 👏 🙌 👐 🤲 🤝 🙏 ✍️ 💪 🫶 🙋 🙇 🤷 🤦 💁 🙆 🙅'],
  ['Hearts','❤️','❤️ 🧡 💛 💚 💙 💜 🤎 🖤 🤍 💔 ❣️ 💕 💞 💓 💗 💖 💘 💝 💟 💯 ✨ ⭐ 🌟 💫 🔥 💥'],
  ['Jewellery','💎','💎 💍 👑 📿 🪙 💰 💵 💸 🏦 ⚖️ 🧾 📦 🛍️ 🎁 🏷️ 🔖 🪞 ⌚ 👜 👛 💼 🧳 🪪'],
  ['Celebrate','🎉','🎉 🎊 🥳 🎂 🍰 🪔 🕯️ 🎆 🎇 🧨 🎈 🎀 🪅 🌸 🌺 🌼 🌻 🌹 💐 🥂 🍾 🍬 🍫 🪷 🛕 🕉️ ☪️ ✝️ 🙏'],
  ['Business','📈','📈 📉 📊 🗓️ 📅 ⏰ ⏳ ✅ ☑️ ❌ ⚠️ ❓ ❗ 📌 📍 📞 📱 💻 🖨️ 📧 📩 📝 📃 📄 🔒 🔑 🚚 🚛 🏪 🏬 🏭 🤑 💳 🧮'],
  ['Food','☕','☕ 🍵 🧋 🥤 🍽️ 🍛 🍚 🍲 🥘 🍕 🍔 🍟 🌮 🥗 🍎 🍌 🍇 🍉 🥭 🍓 🍒 🥥 🍿 🍩 🍪 🍦'],
  ['Travel','🚗','🚗 🛵 🏍️ 🚌 🚆 ✈️ 🚀 🛳️ 🗺️ 🏠 🏢 🏛️ 🌍 🌅 🌄 🌧️ ⛅ ☀️ 🌙 ⭐ 🌈 ❄️ 🌊'],
  ['Flags','🇮🇳','🇮🇳 🏳️ 🏴 🏁 🚩 🇦🇪 🇺🇸 🇬🇧 🇸🇬 🇳🇵 🇧🇩 🇱🇰'],
 ];
 const key='annexprime-recent-emoji';
 let recent=$state<string[]>((()=>{try{return JSON.parse(localStorage.getItem(key)??'[]')}catch{return []}})());
 // svelte-ignore state_referenced_locally
 let tab=$state(recent.length?'Recent':'Smileys');
 function choose(e:string){pick(e);recent=[e,...recent.filter(x=>x!==e)].slice(0,24);try{localStorage.setItem(key,JSON.stringify(recent))}catch{/* private window */}}
</script>
<Tabs.Root bind:value={tab} class="w-[19rem] max-w-[calc(100vw-2rem)] gap-1">
 <ScrollArea orientation="horizontal" class="w-full"><Tabs.List class="w-max">
  {#each groups as [name,icon] (name)}<Tabs.Trigger value={name} title={name} aria-label={name} class="px-1.5 text-lg">{icon}</Tabs.Trigger>{/each}
 </Tabs.List></ScrollArea>
 {#each groups as [name,,list] (name)}
  <Tabs.Content value={name}>
   <p class="text-muted-foreground px-1 pb-1 text-xs font-medium">{name}</p>
   <ScrollArea class="h-56">
    <div class="grid grid-cols-8 gap-0.5 pr-2">
     {#each name==='Recent'?recent:list.split(' ') as e (e)}<button type="button" class="hover:bg-muted grid size-8 place-items-center rounded-md text-xl" aria-label={e} onclick={()=>choose(e)}>{e}</button>
     {:else}<p class="text-muted-foreground col-span-8 p-3 text-center text-sm">Emoji you send show here.</p>{/each}
    </div>
   </ScrollArea>
  </Tabs.Content>
 {/each}
</Tabs.Root>
