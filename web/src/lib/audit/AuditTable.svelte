<script lang="ts">
	import AuditRow from './AuditRow.svelte';
	import { groupRows } from './group';
	import type { AuditRowView } from './types';

	let { rows, names = new Map() }: { rows: AuditRowView[]; names?: Map<string, string> } = $props();
	const groups = $derived(groupRows(rows));
</script>

<!-- A table from 900 px; below that every row is a card (AuditRow's own styles). -->
<table class="audit data" aria-label="Audit log">
	<thead>
		<tr>
			<th scope="col">When</th>
			<th scope="col">Who</th>
			<th scope="col">What</th>
			<th scope="col">Project</th>
		</tr>
	</thead>
	<tbody>
		{#each groups as group (group.rows[0].id)}
			<AuditRow {group} {names} />
		{/each}
	</tbody>
</table>

<style>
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
