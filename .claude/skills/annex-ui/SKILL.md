---
name: annex-ui
description: Build or change AnnexOne web app UI (frontend/, Svelte 5 runes, shadcn-svelte, Tailwind 4) — pages, forms, tables, tiles, dialogs, phone layouts, the workspace store and i18n. Use for any .svelte or frontend/src/lib change.
---

# AnnexOne UI

## Where things are

- `frontend/src/App.svelte` draws the page `routes.ts` names; `router.svelte.ts` moves between them (plain `<a href>`
  links are intercepted, so use `href`, not click handlers, to navigate).
- `src/lib/workspace.svelte.ts` — the signed-in store (`store`): `store.records` (every list, all metals),
  `store.view` (the current metal's), `store.company`, `store.user`, `store.metal`, actions (`store.action(r, 'archive')`,
  `store.addImage(file, use)`, `store.put(r)`). Saves go through it so lists stay in step (delta loading, `loadChanges`).
- `src/lib/api.ts` — `api<Reply<T>>(path, method, body)`; replies are `{message, data}` or `{error}`.
- `src/lib/types.ts` — `ERPRecord`, `Kind`, formatters (`money`, `grams`, `percent`, `dateLabel`, `today`),
  permissions (`canWrite(role, kind)`, `hasFeature`), `imageSrc(id, small)`.
- A rate by weight reads per the unit chosen in the rate boxes (`rateUnits`, `rateunit.svelte.ts`), on pages and papers alike: write
  one kept by the gram with `gramRatePaise(rateUnits.g, paise, milli)`, one kept a kg with `unitRate(paise, rateUnits[unit])`.
- Data in parts: list rows and the rows beside a record hold only the shown fields and say `part`; they never go into
  `store.records` or a save (`store.update` refuses them). A page that needs a whole list says so in its `listKinds`.
- A list page asks through `Answer` (`listpages.svelte.ts`): the page last read is drawn at once, it is asked for again after
  every save here or elsewhere, and an answer that came late, or of another company, is not drawn.
- The bill, order, estimate, retail and payment forms and an order's conversion open before any list is in memory and read customers,
  products and racks through `BillLists` (`src/lib/billlists.svelte.ts`): a short list whole, a long one only what is used. There,
  take them from `lists`, never from `store.records` or `records`, and wait for `lists.stock`, `fetch`, `contents` or `label` before
  counting on a record. A work's form does the same for its products, and asks what it needs of older works, products' steps and
  customers' prices through `WorkForm` (`src/lib/workform.svelte.ts`): the server works it out, so add a new suggestion there.
- Back: `pageMemory(name)` (`router.svelte.ts`) keeps a page's search, tab and rows for when it is come back to, and
  `heldFor(store)` (`held.ts`) the last answers it read. After a save leave a form with `leave(to)`, not `go(to)`. What
  opens over the page carries `{@attach backCloses}` (the kit's dialogs, sheets and menus do), so Back closes it first.
- Files: give a made file out with `saveFile(blob, name)`, a PDF with `savePDF`, one from the server with `takeFile(url,
  name)` (`waiting.svelte.ts`), which show the loader and the Downloaded toast; never a hand-made `<a download>`.
- `src/lib/validate.ts` — `titleWords`, `title` (input handler that title-cases), `validPhone`, `patterns`.
- `src/app.css` — the look (v2.13, Apple's): white page, near-black words, `--primary` blue, soft grey `--muted`, thin
  `--border`. Corners are small (`--radius: 0.5rem`): buttons, fields and choices `rounded-md`, boxes `rounded-lg`, windows and
  floating bars `rounded-xl`; round ones only on small status chips. Use these tokens, not colours of your own. Two things were
  tried and taken back: a grey page (v1.33), and pills with 18–26px corners across the app (v2.13). Links' pages alone are round.
- Its shared classes: `label` (muted small text), `field` (label + input stack), `form-card`, `surface` (a card on its own),
  `grid-form`, `data-table` (with `th.num` / `td.num` for figures), `no-print`. The night theme turns the whole palette
  round by itself: write `text-amber-800` alone, never a `dark:` colour beside it.

## Components: shadcn-svelte first

Build from `$lib/components/ui/*` (Button, Input, NativeSelect, Tabs, ToggleGroup, Table, Popover, Dialog, Sheet,
Card, Badge, DropdownMenu, ContextMenu, Skeleton, Empty…), not hand-rolled divs. The folder holds only the parts some page
uses; what is not there is added as below.

- Missing component: in `frontend/`, copy `package.json` first, run
  `npx shadcn-svelte@1.8.1 add <names> --no-deps-install -y`, then restore `package.json` (the CLI downgrades
  `tailwind-variants` and adds packages).
- Icons: `@lucide/svelte`; inside a Button use `<Icon data-icon="inline-start"/>`.
- Toasts: `toast.success/error` from `svelte-sonner`.
- Tooltips need a `Tooltip.Provider` around them.
- A Popover that must not steal focus from an input (suggestions): `customAnchor`, `trapFocus={false}`,
  `onOpenAutoFocus={e => e.preventDefault()}` — see `BuyerField.svelte`. Its width var is `--bits-floating-anchor-width`.

## Svelte 5 style here

- Runes only: `$state`, `$derived`, `$derived.by`, `$effect`, `$props`, `$bindable`. Function bindings
  (`bind:open={() => a, v => a = v}`) are fine.
- Dense code: one-space indent, several statements a line where they belong together. Comment why, in plain sentences.
- Heavy lists: derive once (`$derived`) and slice for display (`shown.slice(0, limit)` + "Show more"); never loop
  the whole of `store.records` inside markup.

## Layout rules (checked on 375–1366 px)

- Phones first: tables become cards below `md` (`hidden md:block` table + `md:hidden` list).
- Grids use `grid-cols-2 lg:grid-cols-4` (Tailwind's `minmax(0,1fr)`), flex children get `min-w-0`, long text `truncate`.
- Big figures in tiles: add `{@attach fit}` (`$lib/fit`) so ₹ crores and millions of rows shrink to fit, never spill.
- Forms size by their own column: `@container` + `@md:grid-cols-2`, not screen breakpoints.
- Row menus: wrap tables in `TableMenu` with `data-menu={i}` rows (right-click / long-press).
- In `Dialog` (translated on `sm` and up), keep `sticky` to `max-sm:`.

## Speed (v2.20)

- A page's code comes ahead (`ahead.ts`): the most used pages when the app is idle, any other when its link is pointed at or touched, with
  its record (`store.readyPage`) or its first rows (`listAhead` in `Records.svelte`, which must ask in the very words of `srvQuery`). A new
  page goes into `pageCodes` in `App.svelte`, which also draws its outline until its code is here.
- A browser never asks again for a page's code that failed to come once: `App.svelte` (`shut`) loads such a page anew by itself, at most
  once a minute. Try a change there with the chunk refused, once and for good.
- Never draw a list twice and hide one: `{#if shown.cards}` / `{#if shown.table}` (`shown.svelte.ts`). In long rows use `rowButton` and its
  icons (`RowButtons.svelte`), not the kit's Button with a Lucide icon.
- What pending invoices and works hold of a product: `store.loadHolds(metal)`, `store.holdOf(p)`, shown by `OnHold.svelte` (`onhold.ts`).

## Images

- Always `imageSrc(id, true)` (`?size=thumb`) in lists and grids, with `loading="lazy" decoding="async"`, fixed
  size classes and `object-cover`. Full size only in viewers (`ImageViewer.svelte`).
- Upload through `store.addImage` (or `prepareImage` in `api.ts`): one decode, 1600 px JPEG + 480 px thumb.

- A photo that opens large travels with `flight.ts` (`shotOf`, `fly`): hide it at both ends meanwhile, so two never show. Lazy
  pictures fade in by themselves (`photos.ts`). A grid tile that holds a photo needs `grid-rows-[minmax(0,1fr)]`, or a tall
  photo makes its row taller than the tile.

## Motion

One place for the app: the end of `app.css` (`--ease-out-soft`, `--ease-sheet`, `--ease-snap`, `--ease-spring`), by `data-slot`; a
link's page has `link.css`. A page's parts come up one after another by themselves (`arrive` in `App.svelte`,
not when come back to; what was waited for behind an outline only fades in). Put
on by hand: `rise` with `style="--n:2"` (its turn in a grid of tiles), `lift` (a tile that is a link), `press` (a button that is not
the kit's), `drop` (a small panel that opens), `bar-up` (a bar that comes up from below). The mark of the chosen one slides with
`{@attach slideMark}` and `mark-list` (`slidemark.ts`). A window that must be there at once takes `data-quick` (the search). Move only opacity, transform, translate and scale, nothing in long tables or forms, and nothing for reduced
motion (`calm()`). `index.html` draws the page's outline (`#boot`) until `bootDone()` (`boot.ts`).

## i18n

`src/lib/i18n` translates any text node matching its dictionary, user data included. Mark names, captions, hashtags,
cities and phone numbers `translate="no"`.

## Check

```bash
cd frontend && npx svelte-check --tsconfig ./tsconfig.app.json --threshold error
cd frontend && npx vite build --outDir /tmp/dist-check --emptyOutDir
```

Headless Chromium here reports `(hover: hover)` false: `hover:` UI never shows in screenshots; count elements instead.
