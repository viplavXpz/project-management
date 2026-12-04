<script lang="ts">
	import { browser } from '$app/env';
	import Brand from '$lib/ui/Brand.svelte';

	let { data, children } = $props();

	const KEY = 'xp_inapp_hint_dismissed';
	let dismissed = $state(browser ? sessionStorage.getItem(KEY) === '1' : false);

	function dismiss() {
		dismissed = true;
		try {
			sessionStorage.setItem(KEY, '1');
		} catch {
			// Storage can be blocked in in-app browsers: the hint just comes back next time.
		}
	}
</script>

<div class="shell">
	{#if data.inApp && !dismissed}
		<div class="hint" role="note" data-testid="inapp-hint">
			<span>For the best experience, open in Chrome/Safari.</span>
			<button type="button" class="btn quiet" onclick={dismiss}>Dismiss</button>
		</div>
	{/if}
	<main class="center">
		<p class="brand"><Brand size={44} /></p>
		{@render children()}
	</main>
</div>

<style>
	.shell {
		display: flex;
		flex-direction: column;
		min-height: 100dvh;
	}
	.hint {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		padding: var(--space-3) var(--space-4);
		background: var(--surface-3);
		border-bottom: 1px solid var(--border);
		color: var(--text-strong);
	}
	.hint .btn {
		min-height: 44px;
		padding: 0 var(--space-4);
	}
	.center {
		width: 100%;
		max-width: 26rem;
		margin: 0 auto;
		padding: var(--space-6) var(--space-4);
	}
	.brand {
		color: var(--text-strong);
		font: var(--t-head);
		margin: 0 0 var(--space-6);
	}
	/* A large screen: in the middle, a little above it. A phone keeps it at the top (the keyboard). */
	@media (min-width: 768px) and (min-height: 640px) {
		.center {
			margin-block: auto;
			padding-bottom: 14vh;
		}
	}
</style>
