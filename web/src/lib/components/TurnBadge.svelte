<script lang="ts">
	let { turn }: { turn: 'studio' | 'client' } = $props();
</script>

<span class="turn {turn}">{turn === 'client' ? '◔ Client' : '◑ Studio'}</span>

<style>
	.turn {
		white-space: nowrap;
		font-size: 0.85rem;
	}
	.client {
		color: var(--client);
	}
	.studio {
		color: var(--text-2);
	}
</style>
