<script lang="ts">
	/** The numbers of one cut, a total at the foot, and the reasons for "not going ahead". */
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Tooltip from '$lib/ui/Tooltip.svelte';
	import { COLUMNS, HELP, cells, cutLabel, groupName, per100, type NumbersResponse } from './numbers';

	let { numbers }: { numbers: NumbersResponse } = $props();
	const withList = $derived(numbers.by === 'list');
</script>

{#if numbers.rows.length === 0}
	<EmptyState line="No calls or meetings in these days." testid="numbers-empty" />
{:else}
	<!-- The same heading as every list: its name and its count in a grey pill. -->
	<h2 class="heading" data-testid="numbers-count">{groupName(numbers.by)} <span class="pill">{numbers.rows.length}</span></h2>
	<table class="data numbers" aria-label="Numbers by {cutLabel(numbers.by).toLowerCase()}">
		<thead>
			<tr>
				<th scope="col">{cutLabel(numbers.by)}</th>
				{#each COLUMNS as c, i (c.label)}
					<th scope="col" class="num">
						<Tooltip text={HELP[c.label]}>
							{#snippet children({ props })}
								<button type="button" class="hdr" {...props} aria-describedby="numbers-help-{i}">{c.label}</button>
							{/snippet}
						</Tooltip>
						<span class="hdr-card">{c.label}</span>
						<span id="numbers-help-{i}" class="sr-only">{HELP[c.label]}</span>
					</th>
				{/each}
				{#if withList}<th scope="col" class="num">Per 100 people</th>{/if}
			</tr>
		</thead>
		<tbody>
			{#each numbers.rows as r (r.key)}
				<tr data-testid="numbers-row">
					<th scope="row" data-label={cutLabel(numbers.by)}>{r.label}</th>
					{#each cells(r) as c (c.label)}<td class="num" data-label={c.label}>{c.value}</td>{/each}
					{#if withList}<td class="num" data-label="Per 100 people">{per100(r)}</td>{/if}
				</tr>
			{/each}
		</tbody>
		<tfoot>
			<tr data-testid="numbers-total">
				<th scope="row">Total</th>
				{#each cells(numbers.totals) as c (c.label)}<td class="num" data-label={c.label}>{c.value}</td>{/each}
				{#if withList}<td></td>{/if}
			</tr>
		</tfoot>
	</table>
	<!-- The column words are on hover for a mouse; this is the same for a finger. -->
	<details class="means" data-testid="numbers-means">
		<summary>What these columns mean</summary>
		<dl>
			{#each COLUMNS as c (c.label)}
				<div><dt>{c.label}</dt><dd>{HELP[c.label]}</dd></div>
			{/each}
		</dl>
	</details>
{/if}

{#if numbers.reasons.length > 0}
	<section aria-labelledby="reasons-h" class="reasons">
		<h2 id="reasons-h" class="label">Why not going ahead</h2>
		<ul data-testid="numbers-reasons">
			{#each numbers.reasons as r (r.reason)}
				<li><span>{r.reason}</span> <span class="muted">{r.count}</span></li>
			{/each}
		</ul>
	</section>
{/if}

<style>
	.numbers {
		margin-bottom: var(--space-5);
	}
	.heading {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		margin: 0 0 var(--space-2);
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.pill {
		display: inline-flex;
		align-items: center;
		min-height: 20px;
		padding: 0 var(--space-2);
		border-radius: var(--radius-round);
		background: var(--surface-3);
		color: var(--text-2);
		font: var(--t-tiny);
	}
	.means {
		margin: 0 0 var(--space-5);
	}
	.means summary {
		padding-block: 3px;
		color: var(--text-2);
		font: var(--t-label);
	}
	.means dl {
		display: grid;
		gap: var(--space-2);
		margin: var(--space-3) 0 0;
	}
	.means dt {
		font: var(--t-label);
		color: var(--text-strong);
	}
	.means dd {
		margin: 0;
		color: var(--text-2);
	}
	tbody th,
	tfoot th {
		color: var(--text-strong);
		font-weight: 600;
	}
	tfoot td,
	tfoot th {
		font-weight: 600;
	}
	.num {
		font-variant-numeric: tabular-nums;
	}
	/* A heading word that has a hover explanation: it looks like the heading, with a dotted line. */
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
	.hdr-card {
		display: none;
	}
	.reasons ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-1);
	}
	.muted {
		margin-left: var(--space-2);
		color: var(--text-2);
	}
	@media (max-width: 899px) {
		.numbers,
		.numbers tbody,
		.numbers tfoot {
			display: block;
		}
		/* The header row is for screen readers here (a card has its labels beside the numbers): its
		   explanation buttons are not drawn, so a keyboard does not stop on them unseen; the words stay. */
		.numbers .hdr {
			display: none;
		}
		.numbers .hdr-card {
			display: inline;
		}
		.numbers thead {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip-path: inset(50%);
		}
		.numbers tr {
			display: grid;
			gap: var(--space-1);
			padding: var(--space-3) var(--space-4);
		}
		.numbers td {
			display: flex;
			justify-content: space-between;
			padding: 0;
			text-align: right;
		}
		.numbers td[data-label]::before {
			content: attr(data-label);
			color: var(--text-2);
			/* The total's labels read like every card's; its numbers stay bold. */
			font-weight: 400;
		}
		.numbers th {
			padding: 0;
			border-top: 0;
		}
		.numbers td {
			border-top: 0;
		}
		.numbers :global(tbody tr),
		.numbers :global(tfoot tr) {
			border-top: 1px solid var(--border);
		}
	}
</style>
