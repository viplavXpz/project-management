<script lang="ts">
	/**
	 * One line under the toolbar the first times a person opens a table: what the keys do. "Got it"
	 * puts it away for good; otherwise it stops after a few visits. Remembered in this browser.
	 */
	import { onMount } from 'svelte';
	import { HINT_TIMES, hintWanted } from './keys';

	let { text, storageKey = 'xp.table-keys-hint' }: {
		/** The sentence (`keysLine`). */
		text: string;
		/** One memory per browser, shared by every table (a person who knows the keys knows them everywhere). */
		storageKey?: string;
	} = $props();

	let show = $state(false);

	onMount(() => {
		let seen = 0;
		let dismissed = false;
		try {
			const raw = window.localStorage.getItem(storageKey);
			if (raw === 'off') dismissed = true;
			else seen = Math.max(0, Number.parseInt(raw ?? '0', 10) || 0);
		} catch {
			/* no storage: shown once per visit */
		}
		show = hintWanted(seen, dismissed);
		if (show) {
			try {
				window.localStorage.setItem(storageKey, String(Math.min(seen + 1, HINT_TIMES)));
			} catch {
				/* nothing to keep it in */
			}
		}
	});

	function put() {
		show = false;
		try {
			window.localStorage.setItem(storageKey, 'off');
		} catch {
			/* it comes back next visit */
		}
	}
</script>

{#if show}
	<p class="hint" data-testid="keys-hint">
		<span>{text}</span>
		<button type="button" class="btn text" onclick={put} data-testid="keys-hint-dismiss">Got it</button>
	</p>
{/if}

<style>
	.hint {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
