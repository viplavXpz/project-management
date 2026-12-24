<!--
	The rounds of a project, one line each (D4, D41): "Round 2, sent by Asha Rao, Thu 4 Dec
	(2 days late), 9 comments, 1 item approved, counted"; recorded rounds read "added by the
	studio" (client) or "recorded for the client by Lena" (studio). The studio may
	**Mark not counted** with a reason (`round.mark_not_counted`). Mounted by Slices D and E.
-->
<script lang="ts">
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { sendJson } from '$lib/api/client';
	import type { RoundClient, RoundStudio } from './dialogs';
	import { roundHistoryLine, type RoundLineRow } from './round-lines';
	import { noteDetail } from './review-rules';

	let {
		projectId,
		rounds,
		audience,
		canMarkNotCounted = false,
		onchanged
	}: {
		projectId: string;
		rounds: (RoundClient | RoundStudio)[];
		audience: 'client' | 'studio';
		canMarkNotCounted?: boolean;
		onchanged?: () => void;
	} = $props();

	const mutator = useMutator();
	let target = $state<string | null>(null);
	let reason = $state('');
	let reasonError = $state<string | null>(null);
	let message = $state('');
	let open = $state(false);

	function row(r: RoundClient | RoundStudio): RoundLineRow {
		if ('sent_by_side' in r) {
			return {
				...r,
				sent_by: r.sent_by_side === 'client' ? { side: 'client', name: r.sent_by.name } : { side: 'studio' },
				recorded_by: r.on_behalf?.recorded_by.name ?? null,
				extra_status: r.extra_status ?? null
			};
		}
		return { ...r, extra_status: r.extra_status ?? null };
	}

	function ask(id: string) {
		target = id;
		reason = '';
		reasonError = null;
		message = '';
		open = true;
	}

	async function markNotCounted() {
		if (!target || mutator.busy) return;
		// Pressable at once; without a reason it says so (UI audit 23 Dec, no. 76).
		if (reason.trim() === '') {
			reasonError = 'Write the reason.';
			return;
		}
		reasonError = null;
		const result = await mutator.run(
			() => sendJson(fetch, 'POST', `/api/projects/${projectId}/rounds/${target}/not-counted`, { reason: reason.trim() }),
			{ invalidate: false, done: 'The round no longer counts.' }
		);
		if (result.status === 'ok') {
			open = false;
			onchanged?.();
		} else if (result.status === 'error') {
			message = messageOf(result);
		}
	}
</script>

<section class="round-history" aria-label="Feedback rounds">
	{#if rounds.length === 0}
		<EmptyState line="No feedback rounds yet." />
	{:else}
		<ol class="rounds">
			{#each rounds as r (r.id)}
				<li>
					<span>{roundHistoryLine(row(r), audience)}</span>
					{#if noteDetail(row(r).on_behalf?.note)}
						<span class="detail" data-testid="round-note">{noteDetail(row(r).on_behalf?.note)}</span>
					{/if}
					{#if audience === 'studio' && canMarkNotCounted && r.counted && !(r.extra && r.extra_status === 'pending')}
						<button type="button" class="btn quiet small not-counted" onclick={() => ask(r.id)}>
							Mark not counted<span class="sr-only"> (round {r.number})</span>
						</button>
					{/if}
				</li>
			{/each}
		</ol>
	{/if}
</section>

<Dialog bind:open title="Mark this round not counted?" size="sm" dismissible={!mutator.busy}>
	<p>It stays in the history but no longer counts against the included rounds. This cannot be undone.</p>
	<Field label="Reason" error={reasonError}>
		{#snippet children(a)}<textarea class="input" bind:value={reason} maxlength="500" rows="3" oninput={() => (reasonError = null)} {...a.input}></textarea>{/snippet}
	</Field>
	<FormMessage {message} />
	<div class="ui-dialog__actions">
		<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
		<button
			type="button"
			class="btn danger"
			aria-disabled={mutator.busy ? 'true' : undefined}
			onclick={markNotCounted}>Mark not counted</button
		>
	</div>
</Dialog>

<style>
	.rounds {
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.rounds li {
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
	}
	.rounds li > span {
		display: block;
	}
	/* Clear of the sentence above it (UI audit 23 Dec, 69). */
	.not-counted {
		margin-top: var(--space-2);
	}
	.detail {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
</style>
