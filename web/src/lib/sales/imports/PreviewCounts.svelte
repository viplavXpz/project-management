<script lang="ts">
	/** What an import would do, in one sentence, and what to look at before starting. */
	import { countsSentence } from './counts';
	import type { Counts } from './types';

	let { counts, problems, keepWithoutNumber = $bindable(false) }: {
		counts: Counts;
		problems: string[];
		keepWithoutNumber: boolean;
	} = $props();
</script>

<div class="counts" data-testid="preview-counts">
	<p class="sentence" aria-live="polite">{countsSentence(counts)}</p>
	{#if counts.no_number > 0}
		<label class="keep">
			<input type="checkbox" bind:checked={keepWithoutNumber} data-testid="keep-without-number" />
			Bring in the {counts.no_number === 1 ? 'person' : 'people'} without a number as “No number found”
		</label>
	{/if}
	{#if problems.length}
		<ul class="problems">
			{#each problems as p (p)}<li>{p}</li>{/each}
		</ul>
	{/if}
</div>

<style>
	.counts {
		display: grid;
		gap: var(--space-2);
	}
	.sentence {
		margin: 0;
		font: var(--t-lead, inherit);
		font-weight: 600;
	}
	.keep {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--hit);
	}
	.problems {
		margin: 0;
		padding-left: var(--space-5);
		color: var(--text-2);
	}
</style>
