<script lang="ts">
	import AuditRow from './AuditRow.svelte';
	import type { AuditRowView } from './types';

	let { rows }: { rows: AuditRowView[] } = $props();
</script>

<!-- A table from 900 px; below that every row is a card (AuditRow's own styles). -->
<table class="audit" aria-label="Audit log">
	<thead>
		<tr>
			<th scope="col">When (IST)</th>
			<th scope="col">Who</th>
			<th scope="col">What</th>
			<th scope="col">Project</th>
		</tr>
	</thead>
	<tbody>
		{#each rows as row (row.id)}
			<AuditRow {row} />
		{/each}
	</tbody>
</table>

<style>
	.audit {
		width: 100%;
		border-collapse: collapse;
		table-layout: auto;
	}
	th {
		text-align: left;
		padding: var(--space-2) var(--space-3);
		color: var(--text-2);
		font-weight: 600;
		font-size: 0.85rem;
	}
	@media (max-width: 899px) {
		.audit,
		.audit :global(tbody) {
			display: block;
		}
		.audit :global(thead) {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip-path: inset(50%);
		}
	}
</style>
