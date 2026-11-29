<script lang="ts">
	import { toasts } from './toast.svelte';
</script>

<!-- One live region for the whole app; it exists from the start so screen readers announce changes. -->
<div class="toaster" role="status" aria-live="polite">
	{#each toasts as t (t.id)}
		<p class="toast {t.tone}" data-testid="toast">
			<span aria-hidden="true">{t.tone === 'ok' ? '✓' : '!'}</span>
			{t.text}
		</p>
	{/each}
</div>

<style>
	.toaster {
		position: fixed;
		left: 50%;
		bottom: var(--space-5);
		transform: translateX(-50%);
		display: grid;
		gap: var(--space-2);
		z-index: 50;
		width: min(28rem, calc(100vw - 2 * var(--space-4)));
		pointer-events: none;
	}
	.toast {
		margin: 0;
		display: flex;
		gap: var(--space-3);
		align-items: center;
		padding: var(--space-3) var(--space-4);
		border-radius: var(--radius-input);
		background: var(--surface-3);
		color: var(--text-strong);
		border: 1px solid var(--border);
		box-shadow: 0 6px 24px rgb(0 0 0 / 0.45);
		overflow-wrap: anywhere;
	}
	.toast.ok span {
		color: var(--success);
	}
	.toast.error {
		border-color: var(--danger);
	}
	.toast.error span {
		color: var(--danger);
	}
</style>
