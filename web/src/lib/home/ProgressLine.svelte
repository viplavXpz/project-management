<script lang="ts">
	/**
	 * The progress line of a project card (Plan 6 D16): a row of dots joined by a line, one per
	 * milestone, internal ones included. Done is filled, the current one is ringed in orange, the
	 * rest are hollow. The words under it name the current milestone; the accessible form is a
	 * list with each milestone's name and status and `aria-current="step"` on the current one.
	 */
	import { COMPACT_STEPS, donePercent, nowLine, stepLabel } from './home';
	import type { ProgressStep } from './types';

	let { steps }: { steps: ProgressStep[] } = $props();
	const compact = $derived(steps.length > COMPACT_STEPS);
</script>

{#if steps.length > 0}
	<div class="progress">
		{#if compact}
			<div class="bar" aria-hidden="true"><span style:width="{donePercent(steps)}%"></span></div>
		{/if}
		<ol class:dots={!compact} class:list-only={compact} aria-label="Progress">
			{#each steps as s, i (i)}
				<li aria-current={s.current ? 'step' : undefined}>
					{#if !compact}<span class="dot {s.status}" class:current={s.current} aria-hidden="true"></span>{/if}
					<span class="sr-only">{stepLabel(s)}</span>
				</li>
			{/each}
		</ol>
		<p class="now">{nowLine(steps)}</p>
	</div>
{/if}

<style>
	.progress {
		margin: var(--space-3) 0;
	}
	.dots {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		align-items: center;
	}
	/* The line joining the dots. */
	.list-only {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip: rect(0 0 0 0);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.bar {
		height: 8px;
		border-radius: 4px;
		background: var(--border);
		overflow: hidden;
	}
	.bar span {
		display: block;
		height: 100%;
		background: var(--text-2);
	}
	.dots li {
		display: flex;
		align-items: center;
		flex: 1 1 0;
		min-width: 0;
	}
	.dots li:last-child {
		flex: 0 0 auto;
	}
	.dots li:not(:last-child)::after {
		content: '';
		flex: 1 1 auto;
		height: 2px;
		background: var(--border);
		margin: 0 2px;
	}
	.dot {
		flex: 0 0 auto;
		width: 12px;
		height: 12px;
		border-radius: 50%;
		border: 2px solid var(--text-2);
		background: transparent;
		box-sizing: border-box;
	}
	.dot.done {
		background: var(--text-2);
	}
	/* Colour is never the only signal: the ring is also larger, and the words name the step. */
	.dot.current {
		width: 16px;
		height: 16px;
		border-color: var(--text-strong);
	}
	.now {
		margin: var(--space-2) 0 0;
		color: var(--text-2);
		font-size: 13px;
		overflow-wrap: anywhere;
	}
</style>
