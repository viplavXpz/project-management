<script lang="ts">
	/** The line under Today's title: "18 of 50 called" with a thin progress bar, and the banner
	 *  when the sales lead is looking at a rep's day. */
	import { progressLine, progressPercent, viewingLine } from './today';

	let { called, target, viewing = null }: { called: number; target: number; viewing?: string | null } = $props();
</script>

<span class="line">
	<span data-testid="today-progress">{progressLine(called, target)}</span>
	<span
		class="bar"
		role="progressbar"
		aria-label="Called today"
		aria-valuemin="0"
		aria-valuemax={target}
		aria-valuenow={Math.min(called, target)}
		data-testid="today-bar"
	><span class="fill" style:width="{progressPercent(called, target)}%"></span></span>
</span>
{#if viewing}
	<span class="viewing" role="status" data-testid="today-viewing">{viewingLine(viewing)}. Read only.</span>
{/if}

<style>
	.line {
		display: inline-flex;
		align-items: center;
		gap: var(--space-3);
	}
	.bar {
		display: inline-block;
		width: 8rem;
		height: 4px;
		border-radius: var(--radius-round);
		background: var(--surface-3);
		overflow: hidden;
	}
	.fill {
		display: block;
		height: 100%;
		background: var(--text-strong);
	}
	.viewing {
		display: inline-block;
		margin-left: var(--space-3);
		padding: 0 var(--space-2);
		border-radius: var(--radius-round);
		background: var(--surface-2);
		color: var(--text-strong);
	}
</style>
