import type { Component } from 'svelte';

/** A page's or a window's code, whatever it draws: what App.svelte needs to know to get it ready and to say when it did not come. */
export interface PageCode { readonly current: unknown; readonly failed: boolean; preload(): Promise<unknown> }

// Cache loaded Svelte route/dialog components so dynamic chunks load once on demand and revisit synchronously without flicker.
// failed: the code did not come (no connection, or a newer version of the app replaced it on the server); asking again tries again.
export function lazy<P extends Record<string, any>>(load: () => Promise<{ default: Component<P> }>) {
	let mod = $state.raw<Component<P> | null>(null);
	let failed = $state(false);
	let loading: Promise<Component<P> | null> | null = null;
	const preload = () => loading ??= load().then(m => { failed = false; return mod = m.default; }, () => { failed = true; loading = null; return null; });
	return {
		get current() {
			if (!mod && !loading && !failed) void preload();
			return mod;
		},
		get failed() { return failed; },
		preload,
	};
}
