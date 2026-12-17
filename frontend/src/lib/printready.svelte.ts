import type { ApiLabel, PrintingDevice } from './types';
// The company's AnnexOne Desktop computers as the workspace last loaded them (workspace.svelte.ts); the API pushes each one coming
// online or going offline, so Instant Print buttons follow at once wherever they are drawn. labels: the layouts made on the
// company's own APIs (Label APIs), which a record's menu and page offer beside its other prints.
export const printing = $state<{ devices: PrintingDevice[]; labels: ApiLabel[] }>({ devices: [], labels: [] });
