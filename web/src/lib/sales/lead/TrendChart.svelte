<script lang="ts">
	/** A small line chart: one line per rep, a value a week. Each line has its own colour and its
	 *  own dash (never colour alone); the same figures are in a table under it. */
	import { niceMax, type Series } from './judging';

	let { series, labels, name }: { series: Series[]; labels: string[]; name: string } = $props();

	// The palette has eight colours in a fixed order; further reps are in the table only.
	const MOST = 8;
	const DASHES = ['', '8 4', '2 4', '10 4 2 4', '14 4', '4 2', '6 6', '2 2 8 2'];
	const shown = $derived(series.slice(0, MOST));

	const H = 200;
	const LEFT = 36;
	const RIGHT = 24;
	const TOP = 8;
	const FOOT = 24;
	let width = $state(720);
	const max = $derived(niceMax(Math.max(0, ...shown.flatMap((s) => s.values.map((v) => v ?? 0)))));
	const x = (i: number) => LEFT + (labels.length < 2 ? (width - LEFT - RIGHT) / 2 : (i * (width - LEFT - RIGHT)) / (labels.length - 1));
	const y = (v: number) => TOP + (H - TOP - FOOT) * (1 - v / max);
	const path = (values: (number | null)[]) =>
		values
			.map((v, i) => (v == null ? '' : `${i > 0 && values[i - 1] != null ? 'L' : 'M'}${x(i)},${y(v)}`))
			.join(' ');
	// Every week's name when they fit, else every second, third...
	const step = $derived(Math.max(1, Math.ceil(labels.length / Math.max(1, Math.floor((width - LEFT) / 56)))));
	const said = (v: number | null) => (v == null ? '–' : String(Math.round(v * 10) / 10));
</script>

<div class="chart" bind:clientWidth={width} data-testid="numbers-trend-chart">
	<svg viewBox="0 0 {width} {H}" {width} height={H} role="img" aria-label="{name} by week, one line for each rep">
		{#each [0, max / 2, max] as tick (tick)}
			<line class="grid" x1={LEFT} x2={width - RIGHT} y1={y(tick)} y2={y(tick)} />
			<text x={LEFT - 6} y={y(tick) + 4} text-anchor="end">{said(tick)}</text>
		{/each}
		{#each labels as label, i (i)}
			{#if i % step === 0}<text x={x(i)} y={H - 6} text-anchor="middle">{label}</text>{/if}
		{/each}
		{#each shown as s, n (s.id)}
			<g class="s{n}">
				<path d={path(s.values)} stroke-dasharray={DASHES[n]} />
				{#each s.values as v, i (i)}
					{#if v != null}
						<circle cx={x(i)} cy={y(v)} r="4"><title>{s.name}, week of {labels[i]}: {said(v)}</title></circle>
					{/if}
				{/each}
			</g>
		{/each}
	</svg>
</div>
<ul class="legend">
	{#each shown as s, n (s.id)}
		<li class="s{n}">
			<svg width="28" height="8" aria-hidden="true"><path d="M1,4 H27" stroke-dasharray={DASHES[n]} /></svg>
			{s.name}
		</li>
	{/each}
</ul>
{#if series.length > MOST}<p class="hint">The chart draws the first {MOST} reps by name; the figures below have everyone.</p>{/if}
<details>
	<summary>Show the weeks as figures</summary>
	<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
	<div class="scroll" role="region" aria-label="{name} by week" tabindex="0">
		<table class="data">
			<thead>
				<tr>
					<th scope="col">Rep</th>
					{#each labels as label, i (i)}<th scope="col" class="num">{label}</th>{/each}
				</tr>
			</thead>
			<tbody>
				{#each series as s (s.id)}
					<tr>
						<th scope="row">{s.name}</th>
						{#each s.values as v, i (i)}<td class="num">{said(v)}</td>{/each}
					</tr>
				{/each}
			</tbody>
		</table>
	</div>
</details>

<style>
	/* The dataviz reference palette's dark steps, validated on --bg. */
	.s0 {
		--line: #338ced;
	}
	.s1 {
		--line: #e76624;
	}
	.s2 {
		--line: #00a888;
	}
	.s3 {
		--line: #d28e05;
	}
	.s4 {
		--line: #e24d8b;
	}
	.s5 {
		--line: #0aac23;
	}
	.s6 {
		--line: #9887ef;
	}
	.s7 {
		--line: #eb6263;
	}
	.chart {
		width: 100%;
		min-width: 0;
		overflow: hidden;
	}
	svg {
		display: block;
	}
	path {
		fill: none;
		stroke: var(--line);
		stroke-width: 2;
	}
	circle {
		fill: var(--line);
		stroke: var(--bg);
		stroke-width: 2;
	}
	.grid {
		stroke: var(--border);
	}
	text {
		fill: var(--text-2);
		font: var(--t-tiny);
	}
	.legend {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-1) var(--space-4);
		margin: var(--space-2) 0;
		padding: 0;
		list-style: none;
		font: var(--t-label);
	}
	.legend li {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	summary {
		padding-block: 3px;
		color: var(--text-2);
		font: var(--t-label);
		cursor: pointer;
	}
	.scroll {
		overflow-x: auto;
	}
</style>
