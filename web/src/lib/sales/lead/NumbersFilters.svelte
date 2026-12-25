<script lang="ts">
	/** The Numbers page's controls: the days, how to cut them, and the CSV of the same cut. */
	import DateRangePicker from '$lib/ui/DateRangePicker.svelte';
	import Field from '$lib/ui/Field.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { marketOptions } from '../market';
	import { istToday } from '$lib/format';
	import { CUTS, PRESETS, daysLabel, presetOf, presetRange, query, rangeOk, type By, type Preset } from './numbers';

	let {
		from = $bindable(''),
		to = $bindable(''),
		by = $bindable<By>('week'),
		market = $bindable(''),
		repId = '',
		canCut = true,
		onchange
	}: {
		from?: string;
		to?: string;
		by?: By;
		/** '' is all markets. Offered to whoever sees the team. */
		market?: string;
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
	const csv = $derived(`/api/sales/numbers.csv?${query({ from, to, by, repId, market })}`);

	const today = istToday();
	const preset = $derived(presetOf(from, to, today));
	function choose(p: Preset) {
		const r = presetRange(p, today);
		from = r.from;
		to = r.to;
		onchange();
	}

	// On a phone the controls fold behind one "Filters" button, so the numbers come first (UI
	// audit 23 Dec: they filled the whole first screen). From 768 px they are always open.
	let open = $state(false);
	const uid = $props.id();
	// What the folded filters hold, beside their button (round 3, ui no. 6: the phone showed only
	// "Filters", so nobody could tell the period or the market): "25 Nov to 24 Dec · All markets".
	const summary = $derived(
		[
			from && to ? daysLabel(from, to) : '',
			canCut ? (market ? (marketOptions().find((o) => o.value === market)?.label ?? market) : 'All markets') : ''
		]
			.filter(Boolean)
			.join(' · ')
	);

	function picked(r: { start: string; end: string }) {
		if (!r.start || !r.end) return;
		from = r.start;
		to = r.end;
		if (rangeOk(from, to)) onchange();
	}
</script>

<div class="fold">
	<button type="button" class="btn quiet" aria-expanded={open} aria-controls="numbers-filters-{uid}" onclick={() => (open = !open)} data-testid="numbers-filters-toggle"
		>{open ? 'Hide filters' : 'Filters'}</button
	>
	{#if summary}<span class="summary" data-testid="numbers-filters-summary">{summary}</span>{/if}
</div>
<div class="filters" class:open id="numbers-filters-{uid}">
	<!-- Each field in its own cell: wide enough for "Wed, 11 Nov 2026 to Thu, 10 Dec 2026", so Days
	     never runs under Cut by, and all three stay on one row from tablet up. -->
	<div class="cell days">
		<Field label="Days" error={valid ? null : 'Choose up to 400 days.'} width="full">
			{#snippet children(a)}
				<DateRangePicker bind:value={range} label="Days" {...a.kit} onValueChange={picked} />
			{/snippet}
		</Field>
	</div>
	<!-- The usual periods in one press (UX review 7.4). -->
	<div class="cell cut" role="group" aria-label="Quick days">
		<span class="cut-label" aria-hidden="true">Quick</span>
		<div class="cuts">
			{#each PRESETS as p (p)}
				<button type="button" class="btn quiet small choice" aria-pressed={preset === p} onclick={() => choose(p)} data-testid="numbers-preset">{p}</button>
			{/each}
		</div>
	</div>
	{#if canCut}
		<div class="cell market">
			<Field label="Market" width="full">
				{#snippet children(a)}
					<Select
						value={market || 'all'}
						options={[{ value: 'all', label: 'All markets' }, ...marketOptions()]}
						testid="numbers-market"
						{...a.kit}
						onValueChange={(v) => {
							market = v === 'all' ? '' : v;
							if (valid) onchange();
						}}
					/>
				{/snippet}
			</Field>
		</div>
		<!-- The cuts are in plain sight: Week and Rep first, as buttons (nobody has to open a list to
		     find "by rep"). -->
		<div class="cell cut" role="group" aria-label="Cut by">
			<span class="cut-label" aria-hidden="true">Cut by</span>
			<div class="cuts">
				{#each CUTS as c (c.value)}
					<button
						type="button"
						class="btn quiet small choice"
						aria-pressed={by === c.value}
						onclick={() => {
							by = c.value;
							if (valid) onchange();
						}}
						data-testid="numbers-cut-{c.value}">{c.label}</button
					>
				{/each}
			</div>
		</div>
		<a class="btn quiet small csv" href={csv} download data-testid="numbers-csv">Download CSV</a>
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
	.market {
		flex: 0 1 12rem;
	}
	.cut {
		display: grid;
		gap: var(--space-1);
	}
	.cut-label {
		font: var(--t-label);
		color: var(--text-2);
	}
	.cuts {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-1);
	}
	/* The CSV is a side task: a quiet button (an action, not a link: review 4.6) at the end of the row. */
	.csv {
		margin-left: auto;
	}
	.cell {
		min-width: 0;
	}
	.fold {
		display: none;
	}
	.summary {
		min-width: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text);
	}
	@media (max-width: 767px) {
		.fold {
			display: flex;
			flex-wrap: wrap;
			align-items: center;
			gap: var(--space-1) var(--space-3);
			margin-bottom: var(--space-4);
		}
		.filters:not(.open) {
			display: none;
		}
		.days,
		.market,
		.cut {
			flex: 1 1 100%;
		}
		.csv {
			margin-left: 0;
		}
	}
</style>
