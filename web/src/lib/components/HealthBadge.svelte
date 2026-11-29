<script lang="ts">
	import { HEALTH_LABEL, type Health } from '$lib/format';

	let { health }: { health: Health } = $props();

	// Colour is never the only signal: every state has a shape and a word.
	const SHAPE: Record<Health, string> = { on_track: '●', at_risk: '▲', late: '■' };
</script>

<span class="badge {health}"><span aria-hidden="true">{SHAPE[health]}</span> {HEALTH_LABEL[health]}</span>

<style>
	.badge {
		display: inline-flex;
		gap: var(--space-1);
		align-items: center;
		padding: 2px var(--space-3);
		border-radius: 999px;
		border: 1px solid currentColor;
		font-size: 0.85rem;
		white-space: nowrap;
	}
	.on_track {
		color: var(--success);
	}
	.at_risk {
		color: var(--warning);
	}
	.late {
		color: var(--danger);
	}
</style>
