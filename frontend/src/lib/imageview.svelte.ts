// The full-size photo viewer (ImageViewer.svelte, opened once in App.svelte). A product's thumbnail anywhere (the products
// list, its card on a phone, its page, its form, the scanner) opens its photos here, at the one clicked; arrows and swipes go
// through the others.
// images are as stored on the record: image IDs, or data: URLs not yet saved.
interface View { title: string; images: string[]; at: number }
let view = $state<View | null>(null);
export const imageView = {
  get current() { return view; },
  close() { view = null; },
  step(by: number) { if (view && view.images.length > 1) view.at = (view.at + by + view.images.length) % view.images.length; },
  go(at: number) { if (view && at >= 0 && at < view.images.length) view.at = at; },
};

/** Opens the viewer on a record's stored images (IDs or data: URLs), at the one clicked. */
export function viewImages(images: string[], at = 0, title = '') {
  const list = images.filter(Boolean);
  if (!list.length) return;
  view = { title, images: list, at: Math.min(Math.max(0, at), list.length - 1) };
}
