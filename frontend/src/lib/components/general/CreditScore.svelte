<script lang="ts">
 import { creditDays, type CreditScore } from '$lib/types';
 // A customer's credit score: how many days a bill takes to be paid off, on a gauge of green (≤ 30 days), black (≤ 60) and red (more),
 // with the days since their last invoice. compact: a coloured dot and the days, for lists.
 let { score, compact = false }: { score: CreditScore; compact?: boolean } = $props();
 const colours = { green: '#16a34a', black: '#111827', red: '#dc2626', none: '#a1a1aa' };
 const words = { green: 'Pays on time', black: 'Pays slowly', red: 'Pays late', none: 'No bills yet' };
 const most = 90, cx = 60, cy = 60, radius = 48;
 // Days to a point on the half circle: 0 days on the left, 90 or more on the right.
 const at = (days: number, r = radius) => { const a = Math.PI * (1 - Math.min(days, most) / most); return [cx + r * Math.cos(a), cy - r * Math.sin(a)]; };
 const arc = (from: number, to: number) => { const [x1, y1] = at(from), [x2, y2] = at(to); return `M ${x1.toFixed(2)} ${y1.toFixed(2)} A ${radius} ${radius} 0 0 1 ${x2.toFixed(2)} ${y2.toFixed(2)}`; };
 let shown = $derived(Math.max(score.avgDays ?? 0, score.oldestOpenDays));
 let needle = $derived(at(shown, radius - 10));
 let title = $derived(`${words[score.tone]}: ${score.avgDays === null ? 'no bill paid off yet' : `bills paid off in ${score.avgDays} days on average`}${score.open ? `, ${score.open} unpaid (oldest ${score.oldestOpenDays} days)` : ''}${score.lastInvoiceDays !== null ? `, last invoice ${score.lastInvoiceDays} days ago` : ''}`);
</script>
{#if compact}
 <span class="inline-flex items-center gap-1.5 whitespace-nowrap tabular-nums" {title}><span class="size-2.5 shrink-0 rounded-full" style:background={colours[score.tone]}></span>{score.tone === 'none' ? '—' : `${shown} d`}</span>
{:else}
 <div class="grid justify-items-center gap-1 rounded-2xl border p-3 text-center" role="img" aria-label={title} {title}>
  <svg viewBox="0 0 120 72" class="w-40" aria-hidden="true">
   <path d={arc(0, creditDays.green)} stroke={colours.green} stroke-width="10" fill="none"/>
   <path d={arc(creditDays.green, creditDays.black)} stroke={colours.black} stroke-width="10" fill="none"/>
   <path d={arc(creditDays.black, most)} stroke={colours.red} stroke-width="10" fill="none"/>
   {#if score.tone !== 'none'}<line x1={cx} y1={cy} x2={needle[0]} y2={needle[1]} stroke="#111827" stroke-width="2.5" stroke-linecap="round"/>{/if}
   <circle cx={cx} cy={cy} r="4" fill="#111827"/>
   <text x={cx} y="44" text-anchor="middle" font-size="15" font-weight="700" fill={colours[score.tone]}>{score.avgDays ?? (score.open ? score.oldestOpenDays : '—')}</text>
   <text x={cx} y="71" text-anchor="middle" font-size="7.5" fill="#71717a">days to pay a bill</text>
  </svg>
  <strong style:color={colours[score.tone]}>{words[score.tone]}</strong>
  <span class="label">{score.paid} paid off{score.open ? ` · ${score.open} unpaid, oldest ${score.oldestOpenDays} days` : ''}</span>
  <span class="label">Last invoice: {score.lastInvoiceDays === null ? 'none' : score.lastInvoiceDays === 0 ? 'today' : `${score.lastInvoiceDays} day${score.lastInvoiceDays === 1 ? '' : 's'} ago`}</span>
 </div>
{/if}
