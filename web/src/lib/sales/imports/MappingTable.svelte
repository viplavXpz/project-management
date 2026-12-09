<script lang="ts">
	/** Step two for a file: what each column holds. The old sheet's columns are already set. */
	import { TARGETS, columnError } from './mapping';
	import type { ImportColumn, Mapping, Target } from './types';

	let { columns, mapping = $bindable() }: { columns: ImportColumn[]; mapping: Mapping } = $props();

	function choose(i: number, value: string) {
		mapping = mapping.map((t, k) => (k === i ? ((value || null) as Target | null) : t));
	}
</script>

<table class="map" data-testid="mapping-table">
	<caption class="sr-only">What each column of the file holds</caption>
	<thead>
		<tr><th scope="col">Column</th><th scope="col">Examples</th><th scope="col">Holds</th></tr>
	</thead>
	<tbody>
		{#each columns as c, i (i)}
			{@const error = columnError(mapping, i)}
			<tr>
				<th scope="row">{c.header || `Column ${i + 1}`}</th>
				<td class="sample">{c.sample.slice(0, 3).join(' · ')}</td>
				<td>
					<select
						class="input"
						aria-label={`What column ${c.header || i + 1} holds`}
						aria-invalid={error ? 'true' : undefined}
						value={mapping[i] ?? ''}
						onchange={(e) => choose(i, e.currentTarget.value)}
						data-testid="mapping-select"
					>
						<option value="">Leave out</option>
						{#each TARGETS as t (t.value)}
							<option value={t.value}>{t.label}</option>
						{/each}
					</select>
					{#if error}<p class="err" role="alert">{error}</p>{/if}
				</td>
			</tr>
		{/each}
	</tbody>
</table>

<style>
	.map {
		width: 100%;
		border-collapse: collapse;
	}
	th,
	td {
		text-align: left;
		padding: var(--space-2) var(--space-3);
		border-bottom: 1px solid var(--border);
		vertical-align: top;
	}
	thead th {
		font: var(--t-label);
		color: var(--text-2);
	}
	tbody th {
		font-weight: 600;
	}
	.sample {
		color: var(--text-2);
		max-width: 22rem;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.err {
		margin: var(--space-1) 0 0;
		font: var(--t-label);
		color: var(--danger);
	}
	select {
		max-width: 16rem;
	}
	@media (max-width: 767px) {
		.sample {
			display: none;
		}
	}
</style>
