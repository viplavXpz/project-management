<script lang="ts">
	/**
	 * The Inbox tab's count (design §8.6): the number `InboxWatch` keeps (the toast, the page
	 * title and the browser notification are the watcher's).
	 */
	import InboxWatch from './InboxWatch.svelte';

	let count = $state(0);
</script>

<InboxWatch bind:count />
{#if count > 0}
	<span class="badge" data-testid="inbox-count" aria-hidden="true">{count > 99 ? '99+' : count}</span>
	<span class="sr">, {count} waiting</span>
{/if}

<style>
	.badge {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		min-width: 1.25rem;
		height: 1.25rem;
		margin-left: var(--space-2);
		padding: 0 var(--space-1);
		border-radius: var(--radius-round);
		background: var(--text-strong);
		color: var(--bg);
		font: var(--t-tiny);
	}
	.sr {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
	}
</style>
