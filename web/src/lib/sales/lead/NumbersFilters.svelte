<script lang="ts">
	/** The Numbers page's controls: the days, how to cut them, and the CSV of the same cut. */
	import type { Snippet } from 'svelte';
	import DateRangePicker from '$lib/ui/DateRangePicker.svelte';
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
		who,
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
		/** The first control of the row: whose numbers. */
		who?: Snippet;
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
	const errorId = `numbers-days-error-${uid}`;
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
<!-- One row (29 Dec, small laptops): each control says what it is by its own words. -->
<div class="filters" class:open id="numbers-filters-{uid}">
	{#if who}<div class="cell who">{@render who()}</div>{/if}
	<div class="cell days">
		<DateRangePicker
			bind:value={range}
			label="Days"
			text={from && to ? daysLabel(from, to) : undefined}
			invalid={!valid}
			describedBy={valid ? undefined : errorId}
			onValueChange={picked}
		/>
	</div>
	<!-- The usual periods (UX review 7.4). -->
	<div class="cell quick">
		<Select
			value={preset ?? ''}
			options={PRESETS.map((p) => ({ value: p, label: p }))}
			label="Quick days"
			placeholder="Quick days"
			testid="numbers-preset"
			onValueChange={(v) => choose(v as Preset)}
		/>
	</div>
	{#if canCut}
		<div class="cell market">
			<Select
				value={market || 'all'}
				options={[{ value: 'all', label: 'All markets' }, ...marketOptions()]}
				label="Market"
				testid="numbers-market"
				onValueChange={(v) => {
					market = v === 'all' ? '' : v;
					if (valid) onchange();
				}}
			/>
		</div>
		<div class="cell by">
			<Select
				value={by}
				options={CUTS.map((c) => ({ value: c.value, label: `By ${c.label.toLowerCase()}` }))}
				label="Cut by"
				testid="numbers-cut"
				onValueChange={(v) => {
					by = v as By;
					if (valid) onchange();
				}}
			/>
		</div>
		<a class="btn quiet csv" href={csv} download aria-label="CSV: download these numbers" title="Download CSV" data-testid="numbers-csv">CSV</a>
	{/if}
</div>
{#if !valid}<p class="error" id={errorId}>Choose up to 400 days.</p>{/if}

<style>
	.filters {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin-bottom: var(--space-4);
	}
	.cell {
		min-width: 0;
	}
	.who {
		flex: 0 1 12rem;
	}
	.by {
		flex: 0 1 10rem;
	}
	.days {
		flex: 0 1 12rem;
	}
	.quick,
	.market {
		flex: 0 1 9rem;
	}
	/* The CSV is a side task: a quiet button (an action, not a link: review 4.6) at the end of the row. */
	.csv {
		flex: none;
		margin-left: auto;
	}
	@media (min-width: 1024px) {
		.filters {
			flex-wrap: nowrap;
		}
	}
	.error {
		margin: 0 0 var(--space-3);
		color: var(--danger);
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
		/* Whose numbers stays in sight; the rest folds. */
		.filters:not(.open) > :not(.who) {
			display: none;
		}
		.who,
		.days,
		.quick,
		.market,
		.by {
			flex: 1 1 100%;
		}
		.csv {
			margin-left: 0;
		}
	}
</style>
