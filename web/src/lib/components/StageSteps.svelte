<script lang="ts">
	import { STAGES, STAGE_LABEL, type Stage } from '$lib/format';

	let { stage }: { stage: Stage } = $props();
	const index = $derived(STAGES.indexOf(stage));
</script>

<ol class="steps" aria-label="Stage: {STAGE_LABEL[stage]}">
	{#each STAGES as s, i (s)}
		<li class:done={i < index} class:current={i === index} aria-current={i === index ? 'step' : undefined}>
			<span class="dot" aria-hidden="true"></span>
			<span class="label">{STAGE_LABEL[s]}</span>
		</li>
	{/each}
</ol>

<style>
	.steps {
		display: flex;
		list-style: none;
		margin: 0;
		padding: 0;
		gap: var(--space-2);
		font-size: 0.8rem;
	}
	li {
		display: flex;
		align-items: center;
		gap: var(--space-1);
		color: var(--text-2);
	}
	.dot {
		width: 10px;
		height: 10px;
		border-radius: 50%;
		border: 2px solid var(--text-2);
	}
	.done .dot {
		background: var(--text-2);
	}
	.current {
		color: var(--text-strong);
		font-weight: 600;
	}
	.current .dot {
		background: var(--accent);
		border-color: var(--accent);
	}
	@media (max-width: 600px) {
		li:not(.current) .label {
			display: none;
		}
	}
</style>
