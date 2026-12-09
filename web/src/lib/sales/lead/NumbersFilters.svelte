<script lang="ts">
	/** The Numbers page's controls: the days, how to cut them, and the CSV of the same cut. */
	import DateRangePicker from '$lib/ui/DateRangePicker.svelte';
	import Field from '$lib/ui/Field.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { CUTS, query, rangeOk, type By } from './numbers';

	let {
		from = $bindable(''),
		to = $bindable(''),
		by = $bindable<By>('week'),
		repId = '',
		canCut = true,
		onchange
	}: {
		from?: string;
		to?: string;
		by?: By;
		/** Only this rep (the lead opens it from a row, or leaves it empty for the team). */
		repId?: string;
		/** A rep sees their own numbers by week; there is no cut to choose. */
		canCut?: boolean;
		onchange: () => void;
	} = $props();

	let range = $state({ start: '', end: '' });
	$effect(() => {
		range = { start: from, end: to };
	});

	const valid = $derived(rangeOk(from, to));
	const csv = $derived(`/api/sales/numbers.csv?${query({ from, to, by, repId })}`);

	function picked(r: { start: string; end: string }) {
		if (!r.start || !r.end) return;
		from = r.start;
		to = r.end;
		if (rangeOk(from, to)) onchange();
	}
</script>

<div class="filters">
	<Field label="Days" error={valid ? null : 'Choose up to 400 days.'} width="date">
		{#snippet children(a)}
			<DateRangePicker bind:value={range} label="Days" {...a.kit} onValueChange={picked} />
		{/snippet}
	</Field>
	{#if canCut}
		<Field label="Cut by" width="date">
			{#snippet children(a)}
				<Select
					bind:value={by}
					options={CUTS}
					{...a.kit}
					onValueChange={() => {
						if (valid) onchange();
					}}
				/>
			{/snippet}
		</Field>
	{/if}
	{#if canCut}
		<a class="btn quiet" href={csv} download data-testid="numbers-csv">Download CSV</a>
	{/if}
</div>

<style>
	.filters {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-end;
		gap: var(--space-3) var(--space-5);
		margin-bottom: var(--space-5);
	}
</style>
