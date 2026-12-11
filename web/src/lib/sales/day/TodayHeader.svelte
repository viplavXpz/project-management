<script lang="ts">
	/** The line under Today's title: "18 of 50 called" with a thin progress bar, and the banner
	 *  when the sales lead is looking at a rep's day. */
	import { progressLine, progressPercent, viewingLine } from './today';

	let { called, target, viewing = null }: { called: number; target: number; viewing?: string | null } = $props();
</script>

<span class="line">
	<span class="words" data-testid="today-progress">{progressLine(called, target)}</span>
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
	/* Its own row under the title (PageHeader's meta): the words never wrap, the bar takes what is
	   left, up to 8 rem. */
	.line {
		display: flex;
		align-items: center;
		gap: var(--space-3);
	}
	.words {
		flex: none;
		white-space: nowrap;
	}
	.bar {
		display: block;
		flex: 0 1 8rem;
		min-width: 3rem;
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
		display: block;
		width: fit-content;
		margin-top: var(--space-1);
		padding: 0 var(--space-2);
		border-radius: var(--radius-round);
		background: var(--surface-2);
		color: var(--text-strong);
	}
</style>
