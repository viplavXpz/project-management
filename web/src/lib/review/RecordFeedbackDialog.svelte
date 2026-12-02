<!--
	Record a round on the client's behalf (studio, `client_decision.record`, D38): the logged
	comments and the addressed changes the client checked ("looks good"), per-item Approve boxes,
	the round line ("This becomes round 3 of 3" / "This is an extra round: the client asked for
	it"), then Plan 3B's `recordDecision()` asks how and when the client agreed. It sends exactly
	what it showed (D9); on `409 batch_changed` it shows the current lists again. With nothing
	logged (gate P-2), it records the client's answer of checks or item approvals only: no round,
	like the client's own send of that shape.
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { useMutator } from '$lib/ui/mutate.svelte';
	import { outcomeOf, recordDecision } from '$lib/ui/record.svelte';
	import {
		checkedLine,
		recordKind,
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

	// Each opening starts from what the panel says now; a panel read again behind an open dialog (a live
	// update) never takes the ticks away: the server answers `batch_changed` when the list moved.
	let reopened = false;
	$effect.pre(() => {
		if (!open) return;
		untrack(() => {
			if (reopened) {
				reopened = false;
				return;
			}
			shown = { comments: [...panel.logged], verdicts: [...panel.checkable] };
			checks = {};
			approve = {};
			message = '';
			changedNote = '';
		});
	});

	const byId = $derived(new Map(comments.map((c) => [c.id, c])));
	const describe = (id: string): ListedComment => byId.get(id) ?? { id, label: 'Comment', item: '' };
	const approvable = $derived(items.filter((i) => !i.approved));
	const kind = $derived(recordKind(shown, checks, approve));
	const ANSWER_NOTICE = 'This is not a round: it records only what the client checked or approved.';

	/** STUDIO-9: why Next is inactive, and the way on. */
	const NOTHING_NOTICE = 'Nothing to record yet: tick what the client checked or approved, or log their comments first.';

	async function next() {
		message = '';
		changedNote = '';
		const box: { changed: BatchShown | null; answer: SentAnswer | null } = { changed: null, answer: null };
		const round = kind === 'round';
		const listed = [
			...shown.comments.map((id) => describe(id).label),
			...shown.verdicts.filter((id) => checks[id]).map((id) => checkedLine(describe(id).label)),
			...approvable.filter((i) => approve[i.id]).map((i) => `Approved: ${i.name}`)
		];
		open = false;
		await recordDecision({
			title: round ? 'Record the round for the client' : "Record the client's answer",
			summary: round ? recordNotice(panel.round_next) : ANSWER_NOTICE,
			items: listed,
			confirmLabel: round ? 'Record the round' : 'Record the answer',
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
						done: (d) => (d?.number ? `Recorded for the client as round ${d.number}.` : 'Recorded for the client.')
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
			reopened = true;
			open = true;
		}
	}
</script>

<Dialog
	bind:open
	title={shown.comments.length > 0 ? `Record as round ${panel.round_next.number}` : 'Record their answer'}
	size="lg"
	class="record-feedback-dialog"
>
	{#if changedNote}
		<p class="changed" role="status">{changedNote}</p>
	{/if}
	<h3 class="sub">Logged feedback ({shown.comments.length})</h3>
	{#if shown.comments.length === 0}
		<p class="muted">
			Nothing is logged. To record comments, log what the client told you first; you can still record the changes
			they checked or the items they approved.
		</p>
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
				<label><input type="checkbox" bind:checked={checks[id]} /> {checkedLine(describe(id).label)}</label>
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
	<p id="record-kind-{versionId}"><strong>{kind === 'round' ? recordNotice(panel.round_next) : kind === 'answer' ? ANSWER_NOTICE : NOTHING_NOTICE}</strong></p>
	<FormMessage {message} />
	<div class="ui-dialog__actions">
		<button type="button" class="btn secondary" onclick={() => (open = false)}>Cancel</button>
		<button
			type="button"
			class="btn primary"
			aria-disabled={kind === 'nothing'}
			aria-describedby="record-kind-{versionId}"
			onclick={() => kind !== 'nothing' && next()}
			data-testid="record-feedback-next">Next: how they agreed</button
		>
	</div>
</Dialog>

<style>
	.sub {
		font-size: 15px;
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
