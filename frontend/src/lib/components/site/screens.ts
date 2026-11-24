// Screenshots of AnnexOne itself for the home page (screens/), taken signed in to a made-up sample company (Mehta Gold &
// Silver) on a throwaway copy of the app: no real business's data. Each is kept at two widths; shot() gives the <img>
// attributes for one, the smaller first, so a phone downloads the small one.
const files = import.meta.glob('./screens/*.webp', { eager: true, query: '?url', import: 'default' }) as Record<string, string>;
const byName: Record<string, { url: string; w: number }[]> = {};
for (const [path, url] of Object.entries(files)) {
 const m = /\/([a-z0-9-]+)-(\d+)\.webp$/.exec(path);
 if (m) (byName[m[1]] ??= []).push({ url, w: Number(m[2]) });
}
for (const list of Object.values(byName)) list.sort((a, b) => a.w - b.w);

export type ShotName = 'overview' | 'bill-1' | 'bill-2' | 'bill-3' | 'pay-1' | 'pay-2' | 'stock-1' | 'stock-2' | 'stock-3' | 'print-1' | 'print-2' | 'invoices' | 'products' | 'works' | 'phone-overview' | 'phone-rack' | 'invoice-pdf' | 'summary';
export function shot(name: ShotName) {
 const list = byName[name] ?? [];
 return { src: list.at(-1)?.url ?? '', srcset: list.map(x => `${x.url} ${x.w}w`).join(', ') };
}
