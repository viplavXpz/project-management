<!--
	Plan 7 (D24): after 30 s without the live stream, one quiet line says changes will appear when
	the connection is back. Announced politely (role="status"); words, not colour, carry it.
-->
<script lang="ts">
	import { liveStatus, onStatus, type LiveStatus } from './connection.svelte';

	let status = $state<LiveStatus>(liveStatus());

	$effect(() => onStatus((s) => (status = s)));
</script>

<div class="live-status" role="status">
	{#if status === 'offline'}
		<p>Offline: changes will appear when you're back online</p>
	{/if}
</div>

<style>
	.live-status p {
		max-width: 72rem;
		margin: 0 auto;
		padding: var(--space-2) var(--space-4);
		color: var(--text-strong);
		background: var(--surface-2);
		border-bottom: 1px solid var(--border);
		font-size: 0.9rem;
		overflow-wrap: anywhere;
	}
</style>
