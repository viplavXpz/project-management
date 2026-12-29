<script lang="ts">
	/** The days before 14 Dec: month by month, from lead statuses. Approximate, and says so. */
	import { OLD_COLUMNS, oldMonthTitle, type OldCounts, type OldReport } from './judging';

	let { old }: { old: OldReport } = $props();
	const empty = $derived(old.months.every((m) => m.reps.length === 0));
</script>

{#snippet counts(c: OldCounts)}
	{#each OLD_COLUMNS as col (col.key)}<td class="num" data-col={col.key}>{c[col.key]}</td>{/each}
{/snippet}

<section aria-labelledby="old-head" data-testid="numbers-approximate">
	<h2 id="old-head">Before 14 Dec — from lead statuses, approximate</h2>
	<ul class="limits">
		<li>A month is when the lead was last worked, not when it reached the status.</li>
		<li>Each lead's status is taken as of 14 Dec, so a lead that reached DC and later went cold counts as what it became.</li>
		{#if old.future_left_out > 0}
			<li>{old.future_left_out} {old.future_left_out === 1 ? 'lead with a date in the future is' : 'leads with a date in the future are'} left out.</li>
		{/if}
	</ul>
	{#if empty}
		<p class="hint" data-testid="old-empty">No leads were last worked in these days.</p>
	{:else}
		<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
		<div class="scroll" role="region" aria-label="Before 14 Dec, month by month" tabindex="0">
			<table class="data old" data-testid="old-table">
				<thead>
					<tr>
						<th scope="col">Rep</th>
						{#each OLD_COLUMNS as col (col.key)}<th scope="col" class="num" title={col.help}>{col.label}</th>{/each}
					</tr>
				</thead>
				{#each old.months as m (m.label)}
					<tbody>
						<tr class="month"><th scope="colgroup" colspan={OLD_COLUMNS.length + 1}>{oldMonthTitle(m)}</th></tr>
						{#each m.reps as r (r.rep_id ?? '')}
							<tr data-testid="old-line">
								<th scope="row">{r.name}</th>
								{@render counts(r.counts)}
							</tr>
						{:else}
							<tr><td colspan={OLD_COLUMNS.length + 1} class="none">No leads were last worked in this month.</td></tr>
						{/each}
						{#if m.reps.length > 1}
							<tr class="total">
								<th scope="row">Month total</th>
								{@render counts(m.totals)}
							</tr>
						{/if}
					</tbody>
				{/each}
				{#if old.months.length > 1}
					<tfoot>
						<tr class="total">
							<th scope="row">All these months</th>
							{@render counts(old.totals)}
						</tr>
					</tfoot>
				{/if}
			</table>
		</div>
	{/if}
</section>

<style>
	section {
		margin-bottom: var(--space-5);
	}
	h2 {
		margin: 0 0 var(--space-2);
	}
	.limits {
		margin: 0 0 var(--space-3);
		padding-left: var(--space-5);
		max-width: var(--read);
		font: var(--t-label);
		color: var(--text-2);
	}
	.scroll {
		overflow-x: auto;
	}
	.old thead th {
		white-space: normal;
		vertical-align: bottom;
	}
	.old tbody th,
	.old tfoot th {
		border-top: 1px solid var(--border);
		color: var(--text-strong);
		font-weight: 600;
	}
	tr.month th {
		padding-top: var(--space-4);
	}
	tr.total th,
	tr.total td {
		font-weight: 600;
		color: var(--text-strong);
		border-top: 1px solid var(--border);
	}
	.num {
		font-variant-numeric: tabular-nums;
	}
	.none {
		color: var(--text-2);
	}
</style>
