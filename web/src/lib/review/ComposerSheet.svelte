<!--
	The comment composer on a phone (QA-6): a bottom sheet instead of a popover hanging off the
	mark, which opened at the top of the screen and covered the picture. The sheet is fixed to the
	bottom (above the page's bottom bars), is not modal (the player's controls stay usable while a
	range is set) and scrolls the page just enough that the marked point stays visible above it.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import { tick } from 'svelte';
	import { scrollToRevealPoint } from './review-rules';

	let {
		label,
		/** Where the mark is on screen (viewport pixels), or the element a whole-item comment hangs off. */
		at = null,
		onclose,
		children
	}: {
		label: string;
		at?: { x: number; y: number } | HTMLElement | null;
		onclose: () => void;
		children: Snippet;
	} = $props();

	let sheet: HTMLElement | undefined = $state();

	function pointY(): number | null {
		if (!at) return null;
		if (at instanceof HTMLElement) return null;
		return at.y;
	}

	// Keep the marked point above the sheet: scroll the page, never move the picture.
	$effect(() => {
		if (!sheet) return;
		const node = sheet;
		const y = pointY();
		void tick().then(() => {
			const by = scrollToRevealPoint(y, node.getBoundingClientRect().top);
			if (by > 0) window.scrollBy({ top: by, behavior: 'instant' });
		});
	});
</script>

<div class="sheet" role="dialog" aria-label={label} bind:this={sheet} data-testid="composer-sheet" data-bottom-bar>
	<div class="bar">
		<button type="button" class="btn secondary small" aria-label="Close" onclick={onclose}>Close</button>
	</div>
	{@render children()}
</div>

<style>
	.sheet {
		position: fixed;
		left: 0;
		right: 0;
		/* Above the item bar when the page has one (about 64 px), else at the screen's edge. */
		bottom: 0;
		z-index: 60;
		max-height: 55vh;
		overflow-y: auto;
		padding: var(--space-3) var(--space-4) calc(var(--space-3) + env(safe-area-inset-bottom));
		background: var(--surface-1);
		border-top: 2px solid var(--text-strong);
		box-shadow: 0 -8px 24px rgb(0 0 0 / 0.45);
	}
	.bar {
		display: flex;
		justify-content: flex-end;
		margin-bottom: var(--space-1);
	}
	.btn.small {
		min-height: 44px;
	}
</style>
