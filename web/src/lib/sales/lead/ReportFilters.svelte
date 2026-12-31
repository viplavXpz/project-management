<script lang="ts">
	/** The report's controls: the period, its days, the market, and the CSV of the same report. */
	import type { Snippet } from 'svelte';
	import DateRangePicker from '$lib/ui/DateRangePicker.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { istToday } from '$lib/format';
	import { marketOptions } from '../market';
	import { daysLabel, rangeOk } from './numbers';
	import { periodOf, periodOptions, periodRange, reportQuery } from './judging';

	let {
		from,
		to,
		market = '',
		repId = '',
		markets = false,
		csv = false,
		who,
		onchange
	}: {
		from: string;
		to: string;
		/** '' is all markets. */
		market?: string;
		repId?: string;
		/** Offer the market filter (whoever sees the team). */
		markets?: boolean;
		/** Offer the CSV (`sales.numbers`). */
		csv?: boolean;
		who?: Snippet;
		onchange: (to: { from?: string; to?: string; market?: string }) => void;
	} = $props();

	const today = istToday();
	let range = $state({ start: '', end: '' });
	$effect(() => {
		range = { start: from, end: to };
	});
	const valid = $derived(rangeOk(from, to));
</script>

<div class="filters">
	{#if who}<div class="cell who">{@render who()}</div>{/if}
	<div class="cell">
		<Select
			value={periodOf(from, to, today)}
			options={periodOptions(today)}
			label="Period"
			testid="numbers-period"
			onValueChange={(v) => {
				const r = periodRange(v, today);
				if (r) onchange(r);
			}}
		/>
	</div>
	<div class="cell">
		<DateRangePicker
			bind:value={range}
			label="Days"
			max={today}
			{today}
			text={from && to ? daysLabel(from, to) : undefined}
			invalid={!valid}
			onValueChange={(r) => r.start && r.end && onchange({ from: r.start, to: r.end })}
		/>
	</div>
	{#if markets}
		<div class="cell">
			<Select
				value={market || 'all'}
				options={[{ value: 'all', label: 'All markets' }, ...marketOptions()]}
				label="Market"
				testid="numbers-market"
				onValueChange={(v) => onchange({ market: v === 'all' ? '' : v })}
			/>
		</div>
	{/if}
	{#if csv && valid}
		<a class="btn quiet csv" href="/api/sales/numbers/report.csv?{reportQuery({ from, to, market, repId })}" download aria-label="CSV: download these numbers" title="Download CSV" data-testid="numbers-csv">CSV</a>
	{/if}
</div>

<style>
	.filters {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin-bottom: var(--space-4);
	}
	.cell {
		flex: 0 1 12rem;
		min-width: 0;
	}
	.csv {
		flex: none;
		margin-left: auto;
	}
	@media (max-width: 767px) {
		.cell {
			flex: 1 1 100%;
		}
		.csv {
			margin-left: 0;
		}
	}
</style>
