import type { PrintingDevice } from './types';
// The company's AnnexOne Printing computers as the workspace last loaded them (workspace.svelte.ts); the API pushes each one coming
// online or going offline, so Instant Print buttons follow at once wherever they are drawn.
export const printing = $state<{ devices: PrintingDevice[] }>({ devices: [] });
