<script lang="ts">
	/** The foot of a settings section: the one Save, kept in view at the bottom while the form
	 *  scrolls, standing on what is fixed at the window's foot (the phone's bottom bar, the call
	 *  strip: `--page-bottom`); toasts lift over it (`data-bottom-bar`). It reserves its height for
	 *  the browser's scrolling (as `ActionBar`), so a field brought into view (focused, or with the
	 *  phone's keyboard up) stops above it, never under it. */
	import type { Snippet } from 'svelte';
	let { children }: { children: Snippet } = $props();

	let height = $state(0);
	$effect(() => {
		const root = document.documentElement;
		root.style.scrollPaddingBottom = `calc(${height + 8}px + var(--page-bottom))`;
		return () => {
			root.style.scrollPaddingBottom = '';
		};
	});
</script>

<div class="foot" data-bottom-bar bind:offsetHeight={height}>{@render children()}</div>

<style>
	.foot {
		position: sticky;
		flex: 1 1 100%;
		bottom: var(--page-bottom);
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
		justify-content: flex-end;
		margin-top: var(--space-6);
		padding: var(--space-3) 0;
		border-top: 1px solid var(--border);
		background: var(--bg);
		z-index: 1;
	}
	/* 400% zoom or a laptop's short window: a stuck bar would eat the page (A11Y-3, as ActionBar). */
	@media (max-height: 479px) {
		.foot {
			position: static;
		}
	}
</style>
