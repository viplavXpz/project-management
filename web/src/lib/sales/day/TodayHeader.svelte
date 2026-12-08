<script lang="ts">
	/** The line under Today's title: progress towards the day's target, and the banner when the
	 *  sales lead is looking at a rep's day. */
	import { headerLine, viewingLine } from './today';

	let { called, target, viewing = null }: { called: number; target: number; viewing?: string | null } = $props();
</script>

<span data-testid="today-progress">{headerLine(called, target)}</span>
{#if viewing}
	<span class="viewing" role="status" data-testid="today-viewing">{viewingLine(viewing)}. Read only.</span>
{/if}

<style>
	.viewing {
		display: inline-block;
		margin-left: var(--space-3);
		padding: 0 var(--space-2);
		border-radius: var(--radius-pill, 999px);
		background: var(--surface-2);
		color: var(--text-strong);
	}
</style>
