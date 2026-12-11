<script lang="ts">
	/** The foot of a settings section: the one Save, kept in view at the bottom while the form
	 *  scrolls, standing on what is fixed at the window's foot (the phone's bottom bar, the call
	 *  strip: `--page-bottom`); toasts lift over it (`data-bottom-bar`). */
	import type { Snippet } from 'svelte';
	let { children }: { children: Snippet } = $props();
</script>

<div class="foot" data-bottom-bar>{@render children()}</div>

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
