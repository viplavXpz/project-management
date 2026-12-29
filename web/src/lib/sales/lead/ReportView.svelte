<script lang="ts">
	/** The report of one period: from 14 Dec the totals, the reps and the weekly trend; before it
	 *  the approximate months. A period crossing 14 Dec has both, the exact part first. */
	import type { Snippet } from 'svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Select from '$lib/ui/Select.svelte';
	import OldMonths from './OldMonths.svelte';
	import RepTable from './RepTable.svelte';
	import TrendChart from './TrendChart.svelte';
	import { daysLabel, shortDay } from './numbers';
	import { TRENDS, rateParts, tiles, trendSeries, type NumbersReport } from './judging';

	let {
		report,
		team,
		between
	}: {
		report: NumbersReport;
		/** The sales lead's view; else one rep's own figures, with nobody beside them. */
		team: boolean;
		/** What stands between the reps' table and the trend. */
		between?: Snippet;
	} = $props();

	const exact = $derived(report.exact);
	const totals = $derived(exact ? (team ? exact.totals : (exact.reps[0]?.metrics ?? exact.totals)) : null);
	const before = $derived(exact?.previous ? (team ? exact.previous.totals : (exact.previous.reps[0]?.metrics ?? exact.previous.totals)) : null);
	let metric = $state(TRENDS[0].value);
	const metricName = $derived(TRENDS.find((t) => t.value === metric)!.label);
</script>

{#if exact && totals}
	<section data-testid="numbers-exact" aria-label={team ? 'Team totals' : 'Your results'}>
		{#if exact.cut}<p class="note" data-testid="numbers-cut-note">Calls and outcomes are recorded from 14 Dec.</p>{/if}
		<dl class="tiles">
			{#each tiles(totals, before, exact.reps.length > 0) as t (t.key)}
				<div class="tile" data-testid="tile-{t.key}" title={t.help}>
					<dt>{t.label}</dt>
					<dd>{t.value}</dd>
					{#if t.sub}<dd class="small">{t.sub}</dd>{/if}
					{#if t.change}<dd class="small">{t.change}</dd>{/if}
				</div>
			{/each}
		</dl>
		<p class="note" data-testid="numbers-compared">
			{#if exact.previous}
				Changes are from {daysLabel(exact.previous.from, exact.previous.to)}{exact.previous.cut ? ' (only the days from 14 Dec)' : ''}.
			{:else}
				No earlier days with recorded calls to compare with.
			{/if}
		</p>

		{#if exact.reps.length === 0}
			<EmptyState line="No calls or meetings in these days." testid="numbers-empty" />
		{:else}
			<RepTable reps={exact.reps} totals={team ? exact.totals : null} label={team ? 'Numbers by rep' : 'Your numbers'} />
			{#if team && exact.markets.length > 0}
				<p class="note" data-testid="numbers-markets">
					Pick-up rate by market (context only):
					{exact.markets.map((m) => `${m.label} ${rateParts(m.pickup_rate).main}`).join(', ')}.
				</p>
			{/if}
		{/if}
	</section>
{/if}

{@render between?.()}

{#if exact && exact.reps.length > 0}
	<section aria-labelledby="trend-by-week" class="trend">
		<div class="bar">
			<h2 id="trend-by-week">Week by week</h2>
			<div class="metric">
				<Select bind:value={metric} options={TRENDS.map((t) => ({ value: t.value, label: t.label }))} label="What the chart shows" testid="numbers-trend-metric" />
			</div>
		</div>
		<TrendChart series={trendSeries(exact, metric)} labels={exact.weeks.map((w) => shortDay(w.from))} name={metricName} />
	</section>
{/if}

{#if report.approximate}<OldMonths old={report.approximate} />{/if}

<style>
	section {
		margin-bottom: var(--space-5);
	}
	.tiles {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(10rem, 1fr));
		gap: var(--space-2);
		margin: 0 0 var(--space-2);
	}
	.tile {
		padding: var(--space-3) var(--space-4);
		background: var(--surface-1);
		border-radius: var(--radius-card);
	}
	dt {
		font: var(--t-label);
		color: var(--text-2);
	}
	dd {
		margin: 0;
		font: var(--t-title);
		color: var(--text-strong);
		font-variant-numeric: tabular-nums;
	}
	dd.small {
		font: var(--t-tiny);
		color: var(--text-2);
	}
	@media (min-width: 768px) and (max-height: 800px) {
		:global(html[data-shell='sidebar']) .tile dd.small {
			font: var(--t-tiny);
		}
	}
	.note {
		margin: 0 0 var(--space-3);
		font: var(--t-label);
		color: var(--text-2);
	}
	.trend {
		max-width: 60rem;
	}
	.bar {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-4);
		margin-bottom: var(--space-2);
	}
	.metric {
		width: 14rem;
		max-width: 100%;
	}
	.bar h2 {
		margin: 0;
	}
</style>
