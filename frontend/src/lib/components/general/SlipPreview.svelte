<script lang="ts">
 import { slipPages, type Slip, type SlipChoice, type SlipFit } from '$lib/slips';
 import type { Company, LabelSize } from '$lib/types';
 // The pay slips as they will print, small: the same pages, laid out by the same code (slips.ts), in a frame of their own so the app's
 // styles do not touch them. What is ticked shows here at once.
 let { company, slips, choice, label, onfit }: { company: Company; slips: Slip[]; choice: SlipChoice; label: LabelSize; onfit?: (fit: SlipFit) => void } = $props();
 let frame = $state<HTMLIFrameElement>(); let open = $state(false); let room = $state(0);
 let size = $state({ wide: 1, high: 1 });
 const gap = 10;
 $effect(() => {
  const page = open ? frame?.contentDocument : null;
  if (!page) return;
  const { style, body, wide, lay } = slipPages(company, slips, choice, label);
  page.head.innerHTML = `<style>${style}</style><style>html{overflow:hidden}body{padding:${gap}px}.page{background:#fff;box-shadow:0 0 0 1px #d4d4d4;margin-bottom:${gap}px}.page:last-child{margin-bottom:0}</style>`;
  page.body.innerHTML = body;
  const fit = lay(page);
  size = { wide: wide * 96 / 25.4 + 2 * gap, high: page.body.scrollHeight };
  onfit?.(fit);
 });
 // A label or a roll is not blown up beyond twice its size.
 let scale = $derived(Math.min(2, room / size.wide));
</script>

<div class="max-h-[37rem] overflow-x-hidden overflow-y-auto rounded-lg border bg-muted" bind:clientWidth={room}>
 <div class="mx-auto overflow-hidden" style:width="{size.wide * scale}px" style:height="{size.high * scale}px"><iframe bind:this={frame} title="The slips as they will print" srcdoc="<!doctype html><html><head><meta charset='utf-8'></head><body></body></html>" class="pointer-events-none block origin-top-left border-0" style:width="{size.wide}px" style:height="{size.high}px" style:transform="scale({scale})" tabindex="-1" onload={() => open = true}></iframe></div>
</div>
