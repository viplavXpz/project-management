<script lang="ts">
	/** Where the newest "Find numbers and emails" of an Apollo import stands. */
	import { percent } from './counts';
	import { progressLine, resultLine, stopLine, type FetchView } from './apollo-fetch';

	let { fetch: f }: { fetch: FetchView } = $props();
	const pct = $derived(percent(f.done, f.total));
</script>

<div class="fetch" data-testid="apollo-fetch-progress" data-state={f.state}>
	{#if f.state === 'running'}
		<p class="line" aria-live="polite">{progressLine(f)}</p>
		<progress max="100" value={pct} aria-label="Finding numbers and emails">{pct}%</progress>
	{:else if f.state === 'stopped'}
		<p class="line err" role="alert">{stopLine(f.stop_reason)}</p>
		<p class="line">{resultLine(f)}</p>
	{:else}
		<p class="line">{resultLine(f)}</p>
	{/if}
</div>

<style>
	.fetch {
		display: grid;
		gap: var(--space-2);
	}
	.line {
		margin: 0;
	}
	.err {
		color: var(--danger);
	}
	progress {
		width: 100%;
	}
</style>
