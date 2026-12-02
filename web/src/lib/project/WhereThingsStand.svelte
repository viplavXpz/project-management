<script lang="ts">
	/**
	 * What the studio owes next, the review seen last and the finals taken back (Plan 6 D11-D13),
	 * on the client's project page. The facts come from `GET …/progress`; the words are in `standing.ts`.
	 */
	import type { ClientProgress } from '$lib/home/types';
	import { latestSeenLine, nextFromUsLine, withdrawnFinalLine } from './standing';

	let {
		projectId,
		progress,
		canOpenVersion
	}: {
		projectId: string;
		progress: ClientProgress;
		/** The client may open shared versions (`version.view_shared`): the link would 404 otherwise. */
		canOpenVersion: boolean;
	} = $props();

	const today = $derived(progress.today);
	const next = $derived(progress.next_from_us);
	const seen = $derived(progress.latest_seen);
	const finals = $derived(progress.withdrawn_finals);
</script>

{#if next || seen || finals.length > 0}
	<div class="stand" data-testid="where-things-stand">
		{#if next}
			<p class="line" data-testid="next-from-us">{nextFromUsLine(next, today)}</p>
		{/if}
		{#if seen}
			<p class="line" data-testid="latest-seen">
				<span class="text">{latestSeenLine(seen, today)}</span>
				{#if canOpenVersion}
					<a class="open" href="/projects/{projectId}/versions/{seen.version_id}"
						>Open<span class="sr-only">
							{seen.client_number ? `Version ${seen.client_number} of ` : 'the latest version of '}{seen.milestone_name}</span
						></a
					>
				{/if}
			</p>
		{/if}
		{#if finals.length > 0}
			<ul id="finals-withdrawn" class="withdrawn" aria-label="Finals taken back" data-testid="finals-withdrawn">
				{#each finals as f (f.client_number)}
					<li>{withdrawnFinalLine(f, today)}</li>
				{/each}
			</ul>
		{/if}
	</div>
{/if}

<style>
	.stand {
		margin: var(--space-3) 0 var(--space-4);
		display: grid;
		gap: var(--space-3);
		scroll-margin-top: 5rem;
	}
	.line,
	.withdrawn {
		margin: 0;
		overflow-wrap: break-word;
	}
	.line:has(.open) {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		column-gap: var(--space-3);
	}
	.line .text {
		min-width: 0;
		flex: 1 1 14rem;
	}
	.withdrawn {
		padding-left: var(--space-5);
		display: grid;
		gap: var(--space-1);
		scroll-margin-top: 5rem;
	}
	.open {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
		color: var(--text-strong);
		font-weight: 600;
	}
</style>
