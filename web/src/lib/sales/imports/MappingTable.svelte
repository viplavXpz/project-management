<script lang="ts">
	/** Step two for a file: what each column holds. The old sheet's columns are already set. */
	import Select from '$lib/ui/Select.svelte';
	import { TARGETS, columnError } from './mapping';
	import type { ImportColumn, Mapping, Target } from './types';

	let { columns, mapping = $bindable() }: { columns: ImportColumn[]; mapping: Mapping } = $props();

	function choose(i: number, value: string) {
		mapping = mapping.map((t, k) => (k === i ? ((value || null) as Target | null) : t));
	}
</script>

<table class="data map" data-testid="mapping-table">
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
					<div class="pick">
						<Select
							label={`What column ${c.header || i + 1} holds`}
							invalid={!!error}
							value={mapping[i] ?? ''}
							options={[{ value: '', label: 'Leave out' }, ...TARGETS]}
							onValueChange={(v) => choose(i, v)}
							testid="mapping-select"
						/>
					</div>
					{#if error}<p class="err" role="alert">{error}</p>{/if}
				</td>
			</tr>
		{/each}
	</tbody>
</table>

<style>
	.map {
		table-layout: fixed;
	}
	.map :global(th),
	.map :global(td) {
		vertical-align: top;
		overflow-wrap: anywhere;
	}
	tbody th {
		font-weight: 600;
	}
	.sample {
		color: var(--text-2);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.err {
		margin: var(--space-1) 0 0;
		font: var(--t-label);
		color: var(--danger);
	}
	.pick {
		max-width: 16rem;
	}
	/* A phone: each column is a small card, the examples under the name, the picker the full width. */
	@media (max-width: 767px) {
		.map,
		.map :global(tbody),
		.map :global(tr),
		.map :global(th),
		.map :global(td) {
			display: block;
			width: auto;
		}
		.map :global(thead) {
			display: none;
		}
		.map :global(tbody tr) {
			padding: var(--space-2) 0;
			border-top: 1px solid var(--border);
		}
		.map :global(tbody th),
		.map :global(tbody td) {
			padding: var(--space-1) 0;
			border-top: 0;
		}
		.sample {
			white-space: normal;
		}
		.pick {
			max-width: none;
		}
	}
</style>
