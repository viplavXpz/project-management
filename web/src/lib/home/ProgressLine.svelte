<script lang="ts">
	/**
	 * The progress line of a project card (Plan 6 D16): a row of dots joined by a line, one per
	 * milestone, internal ones included. Done is filled, the current one is ringed in orange, the
	 * rest are hollow. The words under it name the current milestone; the accessible form is a
	 * list with each milestone's name and status and `aria-current="step"` on the current one.
	 */
	import { nowLine, stepLabel } from './home';
	import type { ProgressStep } from './types';

	let { steps }: { steps: ProgressStep[] } = $props();
</script>

{#if steps.length > 0}
	<div class="progress">
		<ol class="dots" aria-label="Progress">
			{#each steps as s, i (i)}
				<li aria-current={s.current ? 'step' : undefined}>
					<span class="dot {s.status}" class:current={s.current} aria-hidden="true"></span>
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
		border-color: var(--accent);
	}
	.now {
		margin: var(--space-2) 0 0;
		color: var(--text-2);
		font-size: 0.9rem;
	}
</style>
