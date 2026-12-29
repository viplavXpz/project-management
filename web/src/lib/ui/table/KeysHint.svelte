<script lang="ts">
	/**
	 * One short line under the toolbar the first times a person opens a table: what the keys do,
	 * with "All keys" for the whole sentence and "Got it" on the same line (UI audit, 23 Dec: the
	 * whole sentence took two lines and "Got it" a third, pushing the table down ~90 px). "Got it"
	 * puts it away for good; otherwise it stops after a few visits. Remembered in this browser.
	 * Not on a window under 1440 px (29 Dec): the table's headings carry the sentence as a tooltip
	 * there, and no visit is counted.
	 */
	import { onMount } from 'svelte';
	import Popover from '../Popover.svelte';
	import { HINT_TIMES, hintWanted } from './keys';

	let { text, short = text, storageKey = 'xp.table-keys-hint' }: {
		/** The whole sentence (`keysLine`), a press away. */
		text: string;
		/** The one line shown (`keysShort`). */
		short?: string;
		/** One memory per browser, shared by every table (a person who knows the keys knows them everywhere). */
		storageKey?: string;
	} = $props();

	let show = $state(false);

	onMount(() => {
		if (window.matchMedia('(max-width: 1439.98px)').matches) return;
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
	<div class="hint" data-testid="keys-hint">
		<span class="line" title={text}>{short}</span>
		{#if short !== text}
			<Popover label="Keyboard keys" titled align="start">
				{#snippet trigger({ props })}
					<button {...props} type="button" class="btn text small" data-testid="keys-hint-all">All keys</button>
				{/snippet}
				<p class="all">{text}</p>
			</Popover>
		{/if}
		<button type="button" class="btn text small" onclick={put} data-testid="keys-hint-dismiss">Got it</button>
	</div>
{/if}

<style>
	.hint {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-width: 0;
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.line {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.hint .btn {
		flex: none;
	}
	/* A window made narrow after the line was drawn. */
	@media (max-width: 1439.98px) {
		.hint {
			display: none;
		}
	}
	.all {
		margin: 0;
		max-width: 36ch;
		color: var(--text);
	}
</style>
