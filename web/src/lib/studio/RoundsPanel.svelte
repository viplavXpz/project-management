<!--
	How the reviews went: one line per reviewed milestone (with who approved, how and the note for the
	record) and every feedback round, with "not counted" for a Lead Artist.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { api } from '$lib/api/client';
	import { istToday } from '$lib/format';
	import { reviewLine, type ReviewStateStudio } from '$lib/project/review-summary';
	import RoundHistory from '$lib/review/RoundHistory.svelte';
	import type { RoundStudio } from '$lib/review/dialogs';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { NETWORK_ERROR } from '$lib/ui/mutate.svelte';

	let { projectId, canMarkNotCounted, onchanged }: { projectId: string; canMarkNotCounted: boolean; onchanged: () => void } = $props();

	let review = $state<ReviewStateStudio | null>(null);
	let rounds = $state<RoundStudio[] | null>(null);
	let message = $state('');
	async function load() {
		try {
			const [a, b] = await Promise.all([api(fetch, `/api/projects/${projectId}/review`), api(fetch, `/api/projects/${projectId}/rounds`)]);
			if (!a.ok || !b.ok) throw new Error();
			review = await a.json();
			rounds = await b.json();
		} catch {
			message = NETWORK_ERROR;
		}
	}
	onMount(load);
	const shown = $derived((review?.milestones ?? []).filter((m) => m.state !== 'not_shared'));
</script>

<FormMessage {message} />
{#if review && (review.nobody_can_send || review.nobody_can_approve)}
	<p class="warn" data-testid="nobody-can-note">
		Nobody at the client can {review.nobody_can_send && review.nobody_can_approve ? 'send feedback or approve' : review.nobody_can_send ? 'send feedback' : 'approve'} in
		the portal. Record what they tell you with "Record the client's answer".
	</p>
{/if}
{#if shown.length > 0}
	<ul data-testid="review-summary">
		{#each shown as m (m.milestone_id)}
			{@const l = reviewLine(m, istToday())}
			<li data-testid="review-summary-row" data-state={m.state}>
				{#if m.current_version}<a href="/projects/{projectId}/versions/{m.current_version}">{m.milestone_name}</a>{:else}<strong>{m.milestone_name}</strong>{/if}
				<span>{l.text}</span>
				{#if l.detail}<span class="small">{l.detail}</span>{/if}
			</li>
		{/each}
	</ul>
{/if}
{#if rounds}
	<RoundHistory
		{projectId}
		{rounds}
		audience="studio"
		{canMarkNotCounted}
		onchanged={() => {
			void load();
			onchanged();
		}}
	/>
{:else if !message}<p role="status">Loading.</p>{/if}

<style>
	ul {
		list-style: none;
		margin: 0 0 var(--space-5);
		padding: 0;
		border-top: 1px solid var(--border);
	}
	li {
		display: grid;
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
	}
	a,
	strong {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.small {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.warn {
		margin-top: 0;
		color: var(--warning);
	}
</style>
