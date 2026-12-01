<!--
	The review of each review and Delivery milestone on the project page (Plan 4 Slice D). It reads
	`GET …/review` itself, so the page's loader stays untouched.

	Studio: one line per milestone ("With client since Tue 2 Dec · feedback due Thu 4 Dec",
	"Client · 2 days overdue", "Changes requested (round 2)", "Extra round waiting for a Lead",
	"Approved for the client by Lena · agreed on a call, 4 Dec"), a link to the review, and
	**Reopen review** (a Lead, `version.share`, reason required) on a completed review. Nobody at the
	client able to send or approve is information, never a block (D40). Slice E's `ProjectReview`
	shows the round history and the extra-round cards.

	Client: one line per milestone (ClientProject puts the review items in "Your action" with
	`clientActions` and passes the state it loaded as `review`). Never a lateness penalty, never a
	studio name.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { api, sendJson } from '$lib/api/client';
	import { istToday } from '$lib/format';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import {
		reviewLine,
		type ReviewStateClient,
		type ReviewStateStudio,
		type ReviewStudio
	} from './review-summary';

	let {
		projectId,
		audience,
		can,
		archived = false,
		review = undefined,
		onchanged
	}: {
		projectId: string;
		audience: 'client' | 'studio';
		can: string[];
		archived?: boolean;
		/** The client's review state when the page loaded it already (no second request). */
		review?: ReviewStateClient | null;
		onchanged?: () => void;
	} = $props();

	const mutator = useMutator();
	let studio = $state<ReviewStateStudio | null>(null);
	let loadedClient = $state<ReviewStateClient | null>(null);
	const client = $derived(review ?? loadedClient);
	let reopening = $state<ReviewStudio | null>(null);
	let reopenOpen = $state(false);
	let reason = $state('');
	let message = $state('');
	const today = istToday();

	export async function load() {
		try {
			const res = await api(fetch, `/api/projects/${encodeURIComponent(projectId)}/review`);
			if (!res.ok) return;
			const body = await res.json();
			if (audience === 'studio') studio = body as ReviewStateStudio;
			else loadedClient = body as ReviewStateClient;
		} catch {
			// Extra information: the page stays as it was.
		}
	}
	onMount(() => {
		if (review === undefined) load();
	});

	const canReopen = $derived(audience === 'studio' && can.includes('version.share') && !archived);
	const shared = $derived(
		(studio?.milestones ?? client?.milestones ?? []).filter((m) => m.state !== 'not_shared' || m.milestone_kind === 'review')
	);

	function startReopen(m: ReviewStudio) {
		reopening = m;
		reason = '';
		message = '';
		reopenOpen = true;
	}

	async function reopen() {
		if (!reopening || reason.trim() === '' || mutator.busy) return;
		message = '';
		const result = await mutator.run(
			() =>
				sendJson(fetch, 'POST', `/api/projects/${projectId}/milestones/${reopening!.milestone_id}/review/reopen`, {
					reason: reason.trim()
				}),
			{ invalidate: true, done: 'Review reopened. Share the next version when it is ready.' }
		);
		if (result.status === 'ok') {
			reopenOpen = false;
			await load();
			onchanged?.();
		} else if (result.status === 'error') {
			message = messageOf(result);
		}
	}
</script>

{#if shared.length > 0}
	<section class="card review-summary" aria-labelledby="review-summary-title" data-testid="review-summary">
		<h2 id="review-summary-title">Reviews</h2>
		{#if studio && (studio.nobody_can_send || studio.nobody_can_approve)}
			<p class="note" role="note" data-testid="nobody-can-note">
				{studio.nobody_can_send && studio.nobody_can_approve
					? 'Nobody at the client can send feedback or approve in the portal: log what they tell you and record their approval.'
					: studio.nobody_can_send
						? 'Nobody at the client can send feedback in the portal: log what they tell you.'
						: 'Nobody at the client can approve in the portal: record their approval when they give it.'}
			</p>
		{/if}
		<ul>
			{#each shared as m (m.milestone_id)}
				{@const l = studio ? reviewLine(m as ReviewStudio, 'studio', today) : reviewLine(m, 'client', today)}
				<li class="row" data-testid="review-summary-row" data-state={m.state}>
					<div class="what">
						<strong>{m.milestone_name}</strong>
						<span class="line {l.tone}">
							{#if l.tone === 'warn'}<span aria-hidden="true">⚠ </span>{:else if l.tone === 'good'}<span aria-hidden="true">✓ </span>{/if}{l.text}
						</span>
						{#if l.detail}<span class="detail">{l.detail}</span>{/if}
					</div>
					<div class="actions">
						{#if m.current_version}
							<a href="/projects/{projectId}/versions/{m.current_version}">Open review</a>
						{/if}
						{#if canReopen && m.milestone_kind === 'review' && m.milestone_status === 'done'}
							<button type="button" class="btn secondary" onclick={() => startReopen(m as ReviewStudio)}>Reopen review</button>
						{/if}
					</div>
				</li>
			{/each}
		</ul>
	</section>
{/if}

<Dialog bind:open={reopenOpen} title="Reopen the review of {reopening?.milestone_name ?? ''}?" size="sm" dismissible={!mutator.busy}>
	<p>The milestone goes back to In progress and its approvals stay. Share the next version for the client to review it.</p>
	<label class="field">
		<span>Reason (the client reads it in the project history)</span>
		<textarea bind:value={reason} maxlength="500" rows="3" required></textarea>
	</label>
	<FormMessage {message} />
	<div class="ui-dialog__actions">
		<button type="button" class="btn secondary" onclick={() => (reopenOpen = false)}>Cancel</button>
		<button type="button" class="btn primary" aria-disabled={mutator.busy || reason.trim() === ''} onclick={reopen}>
			Reopen review
		</button>
	</div>
</Dialog>

<style>
	.card {
		display: grid;
		gap: var(--space-3, 0.75rem);
	}
	.card h2 {
		margin: 0;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: 0.5rem;
	}
	li {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: 0.5rem;
		min-width: 0;
	}
	.what {
		display: grid;
		gap: 0.125rem;
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.line.warn {
		color: var(--warn, #9a5b00);
	}
	.line.good {
		color: var(--good, #1d6b3a);
	}
	.detail {
		color: var(--muted, #555);
		font-size: 0.9em;
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0.5rem;
	}
	.actions a,
	.actions .btn {
		min-height: 44px;
		display: inline-flex;
		align-items: center;
	}
	.note {
		margin: 0;
		padding: 0.5rem 0.75rem;
		border: 1px solid var(--border);
		border-radius: 0.5rem;
	}
	.field {
		display: grid;
		gap: 0.25rem;
	}
</style>
