<script lang="ts">
	/** The line above Save: the lead's next action will be kept or cleared, with a one-click switch
	 *  (`next-action-line.ts`). Sends nothing itself: the form sends the line's choice. */
	import type { NextActionLine } from './next-action-line';

	let { line, keep = $bindable<boolean | null>(null) }: { line: NextActionLine; keep?: boolean | null } = $props();
</script>

<p class="keep" data-testid="keep-next-action" data-meeting-next={line.meeting}>
	<span>{line.text}</span>
	{#if line.toggle}
		<button type="button" class="btn quiet small" onclick={() => (keep = !line.keep)} data-testid="keep-next-toggle">{line.toggle}</button>
	{/if}
</p>

<style>
	.keep {
		margin: 0;
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
