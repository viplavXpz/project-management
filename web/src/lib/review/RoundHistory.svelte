<!--
	The rounds of a project, one line each (D4, D41): "Round 2 · sent by Asha Rao · Thu 4 Dec
	(2 days late) · 9 comments · 1 item approved · counted"; recorded rounds read "sent by the
	studio on your behalf" (client) or "recorded for the client by Lena" (studio). The studio may
	**Mark not counted** with a reason (`round.mark_not_counted`). Mounted by Slices D and E.
-->
<script lang="ts">
	import Dialog from '$lib/ui/Dialog.svelte';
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
		message = '';
		open = true;
	}

	async function markNotCounted() {
		if (!target) return;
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

<section class="round-history" aria-labelledby="round-history-title">
	<h3 id="round-history-title">Review rounds</h3>
	{#if rounds.length === 0}
		<p class="muted">No feedback rounds yet.</p>
	{:else}
		<ol class="rounds">
			{#each rounds as r (r.id)}
				<li>
					<span>{roundHistoryLine(row(r), audience)}</span>
					{#if noteDetail(row(r).on_behalf?.note)}
						<span class="detail" data-testid="round-note">{noteDetail(row(r).on_behalf?.note)}</span>
					{/if}
					{#if audience === 'studio' && canMarkNotCounted && r.counted && !(r.extra && r.extra_status === 'pending')}
						<button type="button" class="link-button" onclick={() => ask(r.id)}>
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
	<label class="form-row">
		<span>Reason</span>
		<textarea class="input" bind:value={reason} maxlength="500" rows="3" required></textarea>
	</label>
	<FormMessage {message} />
	<div class="ui-dialog__actions">
		<button type="button" class="btn secondary" onclick={() => (open = false)}>Cancel</button>
		<button
			type="button"
			class="btn danger"
			aria-disabled={mutator.busy || reason.trim() === ''}
			onclick={() => !mutator.busy && reason.trim() !== '' && markNotCounted()}>Mark not counted</button
		>
	</div>
</Dialog>

<style>
	.rounds {
		display: grid;
		gap: 0.4rem;
		padding-left: 1.25rem;
	}
	.rounds li {
		display: flex;
		flex-wrap: wrap;
		gap: 0.5rem;
		align-items: baseline;
	}
	.detail {
		flex-basis: 100%;
		color: var(--text-2);
		font-size: 0.9em;
	}
	.form-row {
		display: grid;
		gap: 0.25rem;
	}
</style>
