<script lang="ts">
	/**
	 * The phone's top strip (spec Part 1, under 768 px): 52 px with the brand, Find (the
	 * magnifier, named "Find") and the bell, whose panel is a sheet there. It sticks to the top,
	 * except on a short window (under 480 px high), where it scrolls with the page (A11Y-3).
	 */
	import NoticeBell from '$lib/notify/NoticeBell.svelte';
	import Brand from '$lib/ui/Brand.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { SEARCH } from '$lib/ui/icons';
	import { openFind } from './find';

	let {
		brand,
		readOnly = false,
		onfind = openFind
	}: {
		/** "Xperienz" or "Xperienz Sales". */
		brand: string;
		/** A preview: notices cannot be marked read. */
		readOnly?: boolean;
		/** Find was pressed (Task F1). */
		onfind?: () => void;
	} = $props();
</script>

<header class="strip" data-testid="top-strip">
	<span class="brand"><Brand size={22} name={brand} /></span>
	<span class="end">
		<button type="button" class="btn icon" aria-label="Find" aria-keyshortcuts="Control+K" aria-haspopup="dialog" onclick={() => onfind()} data-testid="strip-find">
			<Icon path={SEARCH} size={22} />
		</button>
		<NoticeBell {readOnly} />
	</span>
</header>

<style>
	.strip {
		position: sticky;
		top: var(--banner);
		z-index: var(--z-sticky);
		display: flex;
		align-items: center;
		gap: var(--space-3);
		height: var(--strip);
		padding: 0 var(--space-1) 0 var(--space-4);
		background: var(--bg);
		border-bottom: 1px solid var(--border);
		color: var(--text-strong);
		font: var(--t-strong);
	}
	.brand {
		display: inline-flex;
		min-width: 0;
		white-space: nowrap;
	}
	.end {
		display: flex;
		align-items: center;
		margin-left: auto;
	}
	/* A phone on its side or 400% zoom: a stuck strip would eat the page. */
	@media (max-height: 479px) {
		.strip {
			position: static;
		}
	}
</style>
