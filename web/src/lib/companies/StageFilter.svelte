<script lang="ts">
	/** Prospect / Client: three buttons over the Companies table ("All", "Prospects", "Clients"). */
	import type { StageChoice } from '$lib/sales/companies/table/columns';

	let { value, onchange }: { value: StageChoice; onchange: (to: StageChoice) => void } = $props();

	const choices: { value: StageChoice; label: string }[] = [
		{ value: 'all', label: 'All' },
		{ value: 'prospect', label: 'Prospects' },
		{ value: 'client', label: 'Clients' }
	];
</script>

<div class="stage" role="group" aria-label="Show">
	{#each choices as c (c.value)}
		<button type="button" class="btn quiet" class:on={value === c.value} aria-pressed={value === c.value} onclick={() => onchange(c.value)} data-testid="stage-{c.value}">{c.label}</button>
	{/each}
</div>

<style>
	.stage {
		display: flex;
		gap: var(--space-1);
	}
	.on {
		background: var(--surface-3);
		color: var(--text-strong);
	}
</style>
