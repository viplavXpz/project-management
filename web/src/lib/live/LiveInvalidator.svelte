<!--
	Plan 7 (D26): opens the tab's live stream and turns hints into refetches. Each batch's
	changes go to the stores (`onLive`) at once; the SvelteKit dependency keys and API paths they
	make stale are collected and invalidated together after 250 ms of quiet. `reset` and `access`
	refetch everything; `signed_out` goes to sign-in and comes back here afterwards.
-->
<script lang="ts">
	import { goto, invalidate, invalidateAll } from '$app/navigation';
	import { page } from '$app/state';
	import { dispatchChanges, dispatchReset, startLive, type LiveChange } from './connection.svelte';
	import { trackReload } from './reloads';
	import { keysFor, pathsFor, underPath } from './topics';

	const DEBOUNCE_MS = 250;

	$effect(() => {
		const keys = new Set<string>();
		const paths = new Set<string>();
		let timer: ReturnType<typeof setTimeout> | null = null;

		const flush = () => {
			timer = null;
			const k = [...keys];
			const p = [...paths];
			keys.clear();
			paths.clear();
			if (k.length === 0 && p.length === 0) return;
			// Tracked, so a save whose own reload this one overtakes waits for it (./reloads.ts).
			void trackReload(invalidate((url) => k.includes(url.href) || p.some((prefix) => underPath(url.pathname, prefix))));
		};

		const live = startLive({
			onChanges(changes: LiveChange[]) {
				dispatchChanges(changes);
				for (const c of changes) {
					for (const k of keysFor(c)) keys.add(k);
					for (const p of pathsFor(c)) paths.add(p);
				}
				if (timer) clearTimeout(timer);
				timer = setTimeout(flush, DEBOUNCE_MS);
			},
			onReset() {
				dispatchReset();
				void trackReload(invalidateAll());
			},
			onAccess() {
				void trackReload(invalidateAll());
			},
			onSignedOut() {
				const back = page.url.pathname + page.url.search;
				void goto(`/sign-in?return_to=${encodeURIComponent(back)}`);
			}
		});

		return () => {
			if (timer) clearTimeout(timer);
			live.stop();
		};
	});
</script>
