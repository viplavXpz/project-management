<script lang="ts">
	import { weekStart } from '$lib/schedule/dates';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import ScheduleBoard from '$lib/schedule/ScheduleBoard.svelte';

	let { data } = $props();
</script>

<svelte:head><title>Schedule · Xperienz</title></svelte:head>

<!-- The frame paints at once; the window (about 1.5 MB on a big studio) streams in behind it. -->
{#await data.board}
	<PageHeader title="Schedule" />
	<p class="muted" role="status" data-testid="schedule-loading">Loading the schedule…</p>
	<div class="skeleton" aria-hidden="true"></div>
{:then board}
	{#if board.ok}
		<ScheduleBoard data={{
				...data,
				schedule: board.schedule,
				projectInfo: board.projectInfo,
				from: board.from ?? data.from,
				listFrom: board.from ? weekStart(board.from) : data.listFrom
			}} />
	{:else}
		<PageHeader title="Schedule" />
		<p class="error" role="alert">
			{board.message}
			{#if board.signIn}<a href={board.signIn}>Sign in again</a>{/if}
		</p>
	{/if}
{/await}

<style>
	.skeleton {
		height: calc(100vh - 300px);
		min-height: 360px;
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		background: var(--surface-1);
	}
	.error {
		color: var(--danger);
	}
</style>
