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
	<!-- Each field in its own cell: wide enough for "Wed, 11 Nov 2026 to Thu, 10 Dec 2026", so Days
	     never runs under Cut by, and all three stay on one row from tablet up. -->
	<div class="cell days">
		<Field label="Days" error={valid ? null : 'Choose up to 400 days.'} width="full">
			{#snippet children(a)}
				<DateRangePicker bind:value={range} label="Days" {...a.kit} onValueChange={picked} />
			{/snippet}
		</Field>
	</div>
	{#if canCut}
		<div class="cell cut">
			<Field label="Cut by" width="full">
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
		</div>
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
	.days {
		flex: 0 1 22rem;
	}
	.cut {
		flex: 0 1 10rem;
	}
	.cell {
		min-width: 0;
	}
	@media (max-width: 767px) {
		.days,
		.cut {
			flex: 1 1 100%;
		}
	}
</style>
