import type { Component } from 'svelte';

// Cache loaded Svelte route/dialog components so dynamic chunks load once on demand and revisit synchronously without flicker.
export function lazy<P extends Record<string, any>>(load: () => Promise<{ default: Component<P> }>) {
	let mod = $state.raw<Component<P> | null>(null);
	let started = false;
	const preload = () => {
		if (mod) return Promise.resolve(mod);
		if (!started) {
			started = true;
			void load().then(m => { mod = m.default; });
		}
		return null;
	};
	return {
		get current() {
			if (!mod && !started) {
				started = true;
				void load().then(m => { mod = m.default; });
			}
			return mod;
		},
		preload,
	};
}
