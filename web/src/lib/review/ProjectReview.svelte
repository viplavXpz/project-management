<!--
	The review rounds on a project's page (Plan 4 Slice E): the round history (B's `RoundHistory`)
	and, for the studio, an extra round waiting for a Lead (`RequestCard`, labelled by
	`GET …/requests`) with a link to the feedback board; a client reads a one-line "waiting for the
	studio" note instead. It reads `…/rounds` and `…/requests` itself, so the project page's loader
	stays untouched; nothing is shown until a round or a request exists.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { api } from '$lib/api/client';
	import RequestCard from './RequestCard.svelte';
	import RoundHistory from './RoundHistory.svelte';
	import type { RequestClient, RequestStudio, RoundClient, RoundStudio } from './dialogs';

	let {
		projectId,
		audience,
		can
	}: {
		projectId: string;
		audience: 'client' | 'studio';
		can: string[];
	} = $props();

	let rounds = $state<(RoundClient | RoundStudio)[]>([]);
	let requests = $state<(RequestClient | RequestStudio)[]>([]);
	let loaded = $state(false);

	async function load() {
		try {
			const base = `/api/projects/${encodeURIComponent(projectId)}`;
			const [r, q] = await Promise.all([api(fetch, `${base}/rounds`), api(fetch, `${base}/requests`)]);
			if (r.ok) rounds = (await r.json()) as (RoundClient | RoundStudio)[];
			if (q.ok) requests = (await q.json()) as (RequestClient | RequestStudio)[];
		} catch {
			// The page stays as it was: this part is extra information.
		}
		loaded = true;
	}
	onMount(load);

	const extra = $derived(requests.filter((r) => r.kind === 'extra_round'));
	const board = $derived(audience === 'studio' && can.includes('version.view_internal'));
</script>

{#if loaded && (rounds.length > 0 || extra.length > 0)}
	<section class="card" aria-labelledby="project-review-title" data-testid="project-review">
		<h2 id="project-review-title">Review</h2>
		{#each extra as r (r.id)}
			{#if audience === 'studio'}
				<RequestCard {projectId} requestId={r.id} label={r.label} canDecide={can.includes('extra_round.decide')} ondecided={load} />
			{:else}
				<p class="banner" role="status">Waiting for the studio to accept: {r.label}.</p>
			{/if}
		{/each}
		<RoundHistory
			{projectId}
			{rounds}
			{audience}
			canMarkNotCounted={audience === 'studio' && can.includes('round.mark_not_counted')}
			onchanged={load}
		/>
		{#if board}
			<p><a class="board-link" href="/projects/{projectId}/feedback" data-testid="feedback-board-link">Open the feedback board</a></p>
		{/if}
	</section>
{/if}

<style>
	.card {
		display: grid;
		gap: var(--space-3);
	}
	.card h2 {
		margin: 0;
	}
	.banner {
		margin: 0;
		padding: 0.5rem 0.75rem;
		border: 1px solid var(--border);
		border-radius: 0.5rem;
	}
	.board-link {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
		color: var(--text-strong);
	}
</style>
