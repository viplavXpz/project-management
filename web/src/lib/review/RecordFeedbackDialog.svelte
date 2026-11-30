<!--
	Record a round on the client's behalf (studio, `client_decision.record`, D38): the logged
	comments and the addressed changes the client checked ("looks good"), per-item Approve boxes,
	the round line ("This becomes round 3 of 3" / "This is an extra round: the client asked for
	it"), then Plan 3B's `recordDecision()` asks how and when the client agreed. It sends exactly
	what it showed (D9); on `409 batch_changed` it shows the current lists again.
-->
<script lang="ts">
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { useMutator } from '$lib/ui/mutate.svelte';
	import { outcomeOf, recordDecision } from '$lib/ui/record.svelte';
	import {
		recordPayload,
		submitBatch,
		type BatchShown,
		type ListedComment,
		type ListedItem,
		type RoundPanelStudio,
		type SentAnswer
	} from './dialogs';
	import { recordNotice } from './round-lines';

	let {
		open = $bindable(false),
		projectId,
		versionId,
		panel,
		comments,
		items,
		min,
		onrecorded
	}: {
		open?: boolean;
		projectId: string;
		versionId: string;
		panel: RoundPanelStudio;
		comments: ListedComment[];
		items: ListedItem[];
		/** The earliest day the client may have agreed (project creation minus a year). */
		min?: string;
		onrecorded?: (answer: SentAnswer | null) => void;
	} = $props();

	const mutator = useMutator();
	let shown = $state<BatchShown>({ comments: [], verdicts: [] });
	let checks = $state<Record<string, boolean>>({});
	let approve = $state<Record<string, boolean>>({});
	let message = $state('');
	let changedNote = $state('');

	$effect.pre(() => {
		if (open) {
			shown = { comments: [...panel.logged], verdicts: [...panel.checkable] };
			checks = {};
			approve = {};
			message = '';
			changedNote = '';
		}
	});

	const byId = $derived(new Map(comments.map((c) => [c.id, c])));
	const describe = (id: string): ListedComment => byId.get(id) ?? { id, label: 'Comment', item: '' };
	const approvable = $derived(items.filter((i) => !i.approved));

	async function next() {
		message = '';
		changedNote = '';
		const box: { changed: BatchShown | null; answer: SentAnswer | null } = { changed: null, answer: null };
		open = false;
		await recordDecision({
			title: 'Record the round for the client',
			summary: recordNotice(panel.round_next),
			items: shown.comments.map((id) => describe(id).label),
			confirmLabel: 'Record the round',
			min,
			submit: async (agreed) => {
				const result = await mutator.run<SentAnswer>(
					async () => {
						const answer = await submitBatch(
							fetch,
							`/api/projects/${projectId}/versions/${versionId}/record-feedback`,
							recordPayload(shown, checks, approve, agreed),
							'logged'
						);
						box.changed = answer.changed;
						return answer.res;
					},
					{
						invalidate: false,
						done: (d) => `Recorded for the client as round ${d?.number ?? ''}.`.replace(' .', '.')
					}
				);
				if (result.status === 'ok') box.answer = result.data;
				return outcomeOf(result);
			}
		});
		if (box.answer) {
			onrecorded?.(box.answer);
		} else if (box.changed) {
			shown = box.changed;
			changedNote = 'The logged feedback changed meanwhile; check the list again.';
			open = true;
		}
	}
</script>

<Dialog bind:open title="Record as round {panel.round_next.number}" size="lg" class="record-feedback-dialog">
	{#if changedNote}
		<p class="changed" role="status">{changedNote}</p>
	{/if}
	<h3 class="sub">Logged feedback ({shown.comments.length})</h3>
	{#if shown.comments.length === 0}
		<p class="muted">Nothing is logged yet. Log what the client told you first.</p>
	{:else}
		<ul class="list">
			{#each shown.comments as id (id)}
				<li>{describe(id).label}</li>
			{/each}
		</ul>
	{/if}
	{#if shown.verdicts.length > 0}
		<fieldset class="boxes">
			<legend>Changes the client checked</legend>
			{#each shown.verdicts as id (id)}
				<label><input type="checkbox" bind:checked={checks[id]} /> Looks good: {describe(id).label}</label>
			{/each}
		</fieldset>
	{/if}
	{#if approvable.length > 0}
		<fieldset class="boxes">
			<legend>Items the client approved</legend>
			{#each approvable as item (item.id)}
				<label><input type="checkbox" bind:checked={approve[item.id]} /> {item.name}</label>
			{/each}
		</fieldset>
	{/if}
	<p><strong>{recordNotice(panel.round_next)}</strong></p>
	<FormMessage {message} />
	<div class="ui-dialog__actions">
		<button type="button" class="btn secondary" onclick={() => (open = false)}>Cancel</button>
		<button
			type="button"
			class="btn primary"
			aria-disabled={shown.comments.length === 0}
			onclick={() => shown.comments.length > 0 && next()}
			data-testid="record-feedback-next">Next: how they agreed</button
		>
	</div>
</Dialog>

<style>
	.sub {
		font-size: 1rem;
		margin: 0.5rem 0 0;
	}
	.list {
		padding-left: 1.25rem;
	}
	.changed {
		font-weight: 600;
	}
	.boxes {
		display: grid;
		gap: 0.4rem;
		border: 1px solid var(--border);
		border-radius: 0.5rem;
		padding: 0.5rem 0.75rem;
	}
	.boxes label {
		min-height: 44px;
		display: flex;
		align-items: center;
		gap: 0.5rem;
	}
</style>
