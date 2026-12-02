<script lang="ts">
	import { CLIENT_STAGE_LABEL, STAGES, STAGE_LABEL, type Stage } from '$lib/format';

	/** `compact`: only the current stage is labelled (for narrow cards); the rest are named on hover
	 *  and for screen readers. `client`: the stage names as the client reads them. */
	let { stage, compact = false, client = false }: { stage: Stage; compact?: boolean; client?: boolean } = $props();
	const index = $derived(STAGES.indexOf(stage));
	const LABEL = $derived(client ? CLIENT_STAGE_LABEL : STAGE_LABEL);
</script>

<ol class="steps" class:compact aria-label="Stage: {LABEL[stage]}">
	{#each STAGES as s, i (s)}
		<li
			class:done={i < index}
			class:current={i === index}
			aria-current={i === index ? 'step' : undefined}
			title={LABEL[s]}
		>
			<span class="dot" aria-hidden="true"></span>
			<span class="label">{LABEL[s]}</span>
		</li>
	{/each}
</ol>

<style>
	.steps {
		display: flex;
		flex-wrap: wrap;
		list-style: none;
		margin: 0;
		padding: 0;
		gap: var(--space-2) var(--space-3);
		font-size: 13px;
	}
	li {
		display: flex;
		align-items: center;
		gap: var(--space-1);
		color: var(--text-2);
		white-space: nowrap;
	}
	.dot {
		width: 10px;
		height: 10px;
		border-radius: 50%;
		border: 2px solid var(--text-2);
		flex: none;
	}
	.done .dot {
		background: var(--text-2);
	}
	.current {
		color: var(--text-strong);
		font-weight: 600;
	}
	.current .dot {
		background: var(--text-strong);
		border-color: var(--text-strong);
	}
	/* Only the current stage is labelled; the others are dots, named for screen readers. */
	.compact li:not(.current) .label {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip: rect(0 0 0 0);
		white-space: nowrap;
	}
	@media (max-width: 600px) {
		li:not(.current) .label {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip: rect(0 0 0 0);
			white-space: nowrap;
		}
	}
</style>
