<script lang="ts">
	/**
	 * A person on a phone (under 768 px): the two-line row the People list always had. The name is
	 * the link; the first line also holds the status, the second the company, job title and the
	 * follow-up. No grid, no editing: the lead's page does that.
	 */
	import Status from '$lib/ui/Status.svelte';
	import { type PersonRow, isLate, phoneSecondLine } from './columns';

	let { row, statusLabel, today, owner = '' }: {
		row: PersonRow;
		statusLabel: string;
		today: string;
		/** The owner's name, for the sales lead (who sees the whole team); '' when it is the signed-in person. */
		owner?: string;
	} = $props();

	const sub = $derived(phoneSecondLine(row, today, owner));
</script>

<a class="row" href="/sales/people/{row.id}" data-testid="person-row">
	<span class="top">
		<span class="name">{row.name}</span>
		{#if isLate(row, today)}
			<Status kind="late" text="Late: {statusLabel}" />
		{:else}
			<Status kind="neutral" text={statusLabel} />
		{/if}
	</span>
	<span class="sub">
		{sub}
	</span>
</a>

<style>
	.row {
		display: grid;
		gap: var(--space-1);
		min-height: 72px;
		padding: var(--space-3) var(--space-1);
		color: inherit;
		text-decoration: none;
	}
	.top {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
	}
	.name {
		min-width: 0;
		font: var(--t-strong);
		color: var(--text-strong);
		overflow-wrap: anywhere;
	}
	.sub {
		color: var(--text-2);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
</style>
