<script lang="ts">
	let { turn }: { turn: 'studio' | 'client' } = $props();
</script>

<!-- The glyph is decoration: screen readers hear only "Client" or "Studio". -->
<span class="turn {turn}"><span aria-hidden="true">{turn === 'client' ? '◔' : '◑'}</span> {turn === 'client' ? 'Client' : 'Studio'}</span>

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
