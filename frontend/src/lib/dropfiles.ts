// Files and whole folders dropped on the page, or chosen in the browser's own window.
/** A file with the folders it lay in ("Rings/Gold"), '' for a file by itself. */
export interface Dropped { file: File; path: string }
// What computers put into folders by themselves, and nobody means to send.
const litter = /^(\.|~\$|thumbs\.db$|desktop\.ini$|__MACOSX$)/i;
const keep = (d: Dropped) => d.file.size > 0 && ![d.file.name, ...d.path.split('/')].some(n => litter.test(n));

/** What a drop holds. The browser gives its folders only while the drop is being handled, so nothing waits before they are asked for. */
export async function dropped(data: DataTransfer): Promise<Dropped[]> {
 const entries = [...data.items].filter(i => i.kind === 'file').map(i => ({ entry: i.webkitGetAsEntry?.(), file: i.getAsFile() }));
 const out: Dropped[] = [];
 const walk = async (e: FileSystemEntry, path: string): Promise<void> => {
  if (litter.test(e.name)) return;
  if (e.isFile) { out.push({ file: await new Promise<File>((done, no) => (e as FileSystemFileEntry).file(done, no)), path }); return; }
  // A folder answers with a hundred at a time, and with none at its end.
  const reader = (e as FileSystemDirectoryEntry).createReader(), inside = path ? `${path}/${e.name}` : e.name;
  for (;;) { const some = await new Promise<FileSystemEntry[]>((done, no) => reader.readEntries(done, no)); if (!some.length) return; for (const x of some) await walk(x, inside); }
 };
 for (const { entry, file } of entries) if (entry) await walk(entry, ''); else if (file) out.push({ file, path: '' });
 return out.filter(keep);
}
/** The files of a file input, a chosen folder's (webkitdirectory) with where in it they lay. */
export const chosen = (list: FileList | null): Dropped[] => [...(list ?? [])].map(file => ({ file, path: file.webkitRelativePath.split('/').slice(0, -1).join('/') })).filter(keep);

// While there is an area on the page, a file let go beside it does nothing: the browser would leave the app and open the file instead.
let areas = 0;
const stray = (e: DragEvent) => { if (e.defaultPrevented || !e.dataTransfer?.types.includes('Files')) return; e.preventDefault(); e.dataTransfer.dropEffect = 'none'; };
const guard = (on: boolean) => { for (const kind of ['dragover', 'drop'] as const) { if (on) window.addEventListener(kind, stray); else window.removeEventListener(kind, stray); } };

// {@attach droparea(take, over)}: files can be dropped on the element. over hears whether some are held above it. An area inside another
// takes what is dropped on it, and the outer one leaves it alone.
export const droparea = (take: (files: Dropped[]) => void, over: (on: boolean) => void) => (node: HTMLElement) => {
 const holds = (e: DragEvent) => !!e.dataTransfer?.types.includes('Files');
 const drag = (e: DragEvent) => { if (!holds(e)) return; if (e.defaultPrevented) { over(false); return; } e.preventDefault(); if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy'; over(true); };
 const leave = (e: DragEvent) => { if (!node.contains(e.relatedTarget as Node | null)) over(false); };
 const drop = (e: DragEvent) => { over(false); if (!holds(e) || e.defaultPrevented || !e.dataTransfer) return; e.preventDefault(); void dropped(e.dataTransfer).then(f => { if (f.length) take(f); }); };
 if (!areas++) guard(true);
 node.addEventListener('dragenter', drag); node.addEventListener('dragover', drag); node.addEventListener('dragleave', leave); node.addEventListener('drop', drop);
 return () => { node.removeEventListener('dragenter', drag); node.removeEventListener('dragover', drag); node.removeEventListener('dragleave', leave); node.removeEventListener('drop', drop); if (!--areas) guard(false); };
};

// ----- the page's own tiles -----
// Files and folders already on the page are dragged onto a folder of it to move them. They travel under a type of their own, so an area
// for new files leaves them alone. The page keeps which they are; the browser only carries that there are some.
const tiles = 'application/x-annex-items';
/** Starts dragging tiles; label is what the hand is seen carrying ("3 items"). */
export function carryTiles(e: DragEvent, label: string) {
 if (!e.dataTransfer) return;
 e.dataTransfer.setData(tiles, '1'); e.dataTransfer.effectAllowed = 'move';
 const tag = Object.assign(document.createElement('div'), { textContent: label, className: 'fixed -top-24 left-0 max-w-64 truncate rounded-full bg-black px-3 py-1.5 text-sm font-medium text-white' });
 document.body.append(tag); e.dataTransfer.setDragImage(tag, 14, 14); setTimeout(() => tag.remove());
}
/** {@attach tilearea(may, take, over)}: the page's tiles can be let go on the element while may says so; over hears whether some are held above it. */
export const tilearea = (may: () => boolean, take: () => void, over: (on: boolean) => void) => (node: HTMLElement) => {
 const holds = (e: DragEvent) => !!e.dataTransfer?.types.includes(tiles) && may();
 const drag = (e: DragEvent) => { if (!holds(e)) return; e.preventDefault(); if (e.dataTransfer) e.dataTransfer.dropEffect = 'move'; over(true); };
 const leave = (e: DragEvent) => { if (!node.contains(e.relatedTarget as Node | null)) over(false); };
 const drop = (e: DragEvent) => { over(false); if (!holds(e)) return; e.preventDefault(); take(); };
 node.addEventListener('dragenter', drag); node.addEventListener('dragover', drag); node.addEventListener('dragleave', leave); node.addEventListener('drop', drop);
 return () => { node.removeEventListener('dragenter', drag); node.removeEventListener('dragover', drag); node.removeEventListener('dragleave', leave); node.removeEventListener('drop', drop); };
};
