<script lang="ts">
	/** The reps side by side, by name (never ranked), under Results / Skill / Effort / Discipline.
	 *  Pick-up rate stands outside them: it is context. */
	import Tooltip from '$lib/ui/Tooltip.svelte';
	import { GROUPS, PICKUP, type Column, type RepLine, type RepMetrics } from './judging';

	let { reps, totals, label }: { reps: RepLine[]; totals: RepMetrics | null; label: string } = $props();

	const columns = GROUPS.flatMap((g) => g.columns);
	const all = [...columns, PICKUP];
	const uid = $props.id();
</script>

{#snippet head(c: Column, rowspan: number)}
	<th scope="col" class="num" {rowspan} class:context={c === PICKUP}>
		<Tooltip text={c.help}>
			{#snippet children({ props })}
				<button type="button" class="hdr" {...props} aria-describedby="{uid}-{c.key}">{c.label}</button>
			{/snippet}
		</Tooltip>
		<span id="{uid}-{c.key}" class="sr-only">{c.help}</span>
	</th>
{/snippet}

{#snippet cells(m: RepMetrics)}
	{#each all as c (c.key)}
		{@const v = c.cell(m)}
		<td class="num" class:context={c === PICKUP} data-col={c.key}>
			<span class="main">{v.main}</span>
			{#if v.sub}<span class="sub">{v.sub}</span>{/if}
		</td>
	{/each}
{/snippet}

<!-- A narrow window scrolls the table, never the page: reachable by keyboard. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div class="scroll" role="region" aria-label={label} tabindex="0">
	<table class="data reps" aria-label={label} data-testid="rep-table">
		<thead>
			<tr>
				<th scope="col" rowspan="2">Rep</th>
				{#each GROUPS as g (g.label)}<th scope="colgroup" colspan={g.columns.length} class="group">{g.label}</th>{/each}
				{@render head(PICKUP, 2)}
			</tr>
			<tr>
				{#each columns as c (c.key)}{@render head(c, 1)}{/each}
			</tr>
		</thead>
		<tbody>
			{#each reps as r (r.rep_id)}
				<tr data-testid="rep-line">
					<th scope="row">{r.name}</th>
					{@render cells(r.metrics)}
				</tr>
			{/each}
		</tbody>
		{#if totals && reps.length > 1}
			<tfoot>
				<tr data-testid="rep-total">
					<th scope="row">Team</th>
					{@render cells(totals)}
				</tr>
			</tfoot>
		{/if}
	</table>
</div>

<style>
	.scroll {
		overflow-x: auto;
	}
	.reps :global(th),
	.reps :global(td) {
		padding-inline: var(--space-2);
	}
	/* Headings wrap, so eleven columns fit a 1366 window. */
	.reps thead th {
		white-space: normal;
		vertical-align: bottom;
	}
	.reps thead th.group {
		text-align: center;
		border-bottom: 1px solid var(--border);
		color: var(--text-strong);
	}
	.reps tbody th,
	.reps tfoot th {
		color: var(--text-strong);
		font-weight: 600;
		border-top: 1px solid var(--border);
	}
	.reps tfoot td {
		border-top: 1px solid var(--border);
		font-weight: 600;
	}
	.reps tbody th {
		white-space: nowrap;
	}
	.num {
		font-variant-numeric: tabular-nums;
	}
	.main {
		display: block;
		color: var(--text-strong);
		white-space: nowrap;
	}
	.sub {
		display: block;
		font: var(--t-tiny);
		color: var(--text-2);
		white-space: nowrap;
	}
	.context .main {
		color: var(--text-2);
	}
	th.context {
		border-left: 1px solid var(--border);
	}
	td.context {
		border-left: 1px solid var(--border);
	}
	.hdr {
		padding: 3px 0;
		border: 0;
		background: none;
		color: inherit;
		font: inherit;
		text-align: inherit;
		cursor: help;
		text-decoration: underline dotted;
		text-underline-offset: 4px;
	}
</style>
