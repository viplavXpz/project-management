<script lang="ts">
	/**
	 * A client's page that takes more than a moment: the outline of a page over the old one, read
	 * out once. Nothing flashes on a quick connection.
	 */
	import { navigating } from '$app/state';

	let slow = $state(false);
	$effect(() => {
		// A link that only moves on the same page (#plan) loads nothing.
		const to = navigating.to?.url;
		const from = navigating.from?.url;
		if (!to || to.pathname === from?.pathname) {
			slow = false;
			return;
		}
		const timer = setTimeout(() => (slow = true), 400);
		return () => {
			clearTimeout(timer);
			slow = false;
		};
	});
</script>

<div role="status" class="live">{#if slow}<span class="sr-only">Loading</span>{/if}</div>
{#if slow}
	<div class="skeleton" aria-hidden="true" data-testid="loading">
		<div class="page">
			<span class="bar title"></span>
			<span class="bar block"></span>
			<span class="bar"></span>
			<span class="bar"></span>
			<span class="bar"></span>
		</div>
	</div>
{/if}

<style>
	.skeleton {
		position: fixed;
		inset: var(--top) 0 0;
		z-index: var(--z-sticky);
		background: var(--bg);
		padding: var(--space-6) var(--space-4);
	}
	.page {
		max-width: 720px;
		margin: 0 auto;
		display: grid;
		gap: var(--space-4);
	}
	.bar {
		height: 20px;
		background: var(--surface-1);
		border-radius: var(--radius-s);
	}
	.title {
		width: 45%;
		height: 28px;
	}
	.block {
		height: 160px;
		border-radius: var(--radius-card);
	}
</style>
