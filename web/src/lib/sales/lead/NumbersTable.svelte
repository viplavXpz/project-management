<script lang="ts">
	/** The numbers of one cut, a total at the foot, and the reasons for "not going ahead". */
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import { COLUMNS, cells, cutLabel, per100, type NumbersResponse } from './numbers';

	let { numbers }: { numbers: NumbersResponse } = $props();
	const withList = $derived(numbers.by === 'list');
</script>

{#if numbers.rows.length === 0}
	<EmptyState line="No calls or meetings in these days." testid="numbers-empty" />
{:else}
	<table class="numbers" aria-label="Numbers by {cutLabel(numbers.by).toLowerCase()}">
		<thead>
			<tr>
				<th scope="col">{cutLabel(numbers.by)}</th>
				{#each COLUMNS as c (c.label)}<th scope="col" class="n">{c.label}</th>{/each}
				{#if withList}<th scope="col">Per 100 people</th>{/if}
			</tr>
		</thead>
		<tbody>
			{#each numbers.rows as r (r.key)}
				<tr data-testid="numbers-row">
					<th scope="row" data-label={cutLabel(numbers.by)}>{r.label}</th>
					{#each cells(r) as c (c.label)}<td class="n" data-label={c.label}>{c.value}</td>{/each}
					{#if withList}<td data-label="Per 100 people">{per100(r)}</td>{/if}
				</tr>
			{/each}
		</tbody>
		<tfoot>
			<tr data-testid="numbers-total">
				<th scope="row">Total</th>
				{#each cells(numbers.totals) as c (c.label)}<td class="n" data-label={c.label}>{c.value}</td>{/each}
				{#if withList}<td></td>{/if}
			</tr>
		</tfoot>
	</table>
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
		width: 100%;
		border-collapse: collapse;
		margin-bottom: var(--space-5);
	}
	th,
	td {
		padding: var(--space-2) var(--space-3);
		text-align: left;
		color: var(--text);
	}
	thead th {
		color: var(--text-2);
		font: var(--t-label);
	}
	tbody th,
	tfoot th {
		color: var(--text-strong);
		font-weight: 600;
	}
	tbody tr,
	tfoot tr {
		border-top: 1px solid var(--border);
	}
	tfoot td,
	tfoot th {
		font-weight: 600;
	}
	.n {
		text-align: right;
		font-variant-numeric: tabular-nums;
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
		}
	}
</style>
