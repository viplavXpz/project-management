<!--
	The round counter next to the review actions: "Round 2 of 3", the extra-round line, or
	"Every feedback round needs the studio's OK" (limit 0). Text, never colour alone.
-->
<script lang="ts">
	import { roundLine, type RoundNextView } from './round-lines';

	let { next, audience = 'client' }: { next: RoundNextView; audience?: 'client' | 'studio' } = $props();
</script>

<span class="round-badge" class:extra={next.extra} data-testid="round-badge">{roundLine(next, audience)}</span>

<style>
	.round-badge {
		display: inline-block;
		padding: 0.15rem 0.6rem;
		border: 1px solid var(--border);
		border-radius: 999px;
		font-size: 0.875rem;
	}
	.round-badge.extra {
		border-style: dashed;
		font-weight: 600;
	}
</style>
