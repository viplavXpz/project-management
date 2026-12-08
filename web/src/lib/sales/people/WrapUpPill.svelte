<script lang="ts">
	/** The shrunk wrap-up card: it cannot be dismissed, only opened. */
	import { pillText } from './wrapup-form';

	let { onopen }: { onopen: () => void } = $props();
</script>

<button type="button" class="pill" onclick={onopen} data-testid="wrapup-pill">{pillText()}</button>

<style>
	.pill {
		position: fixed;
		right: var(--space-4);
		bottom: var(--space-4);
		z-index: 40;
		min-height: var(--hit);
		padding: 0 var(--space-5);
		border: 1px solid var(--text-strong);
		border-radius: var(--radius-round);
		background: var(--text-strong);
		color: var(--surface-1);
		font: var(--t-strong);
		cursor: pointer;
		box-shadow: var(--shadow-2, 0 2px 8px rgb(0 0 0 / 0.2));
	}
	.pill:focus-visible {
		outline: 2px solid var(--focus);
		outline-offset: 2px;
	}
</style>
