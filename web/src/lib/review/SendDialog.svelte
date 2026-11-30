<!--
	Send feedback to the studio (client, D2–D9). Lists the drafts it will send (grouped by item,
	with authors; held-back drafts are shown as left out), the "looks good" checks, and, for those
	who may approve, per-item Approve boxes (unticked by default; items without comments read
	"No comments: approve?"). The round line and the extra-round notice come before the button.
	Send posts exactly the ids it showed (D9); on `409 batch_changed` it shows the current lists
	("Your team changed the drafts; check the list again") and the next press sends those.
-->
<script lang="ts">
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import {
		sendPayload,
		submitBatch,
		type BatchShown,
		type ListedComment,
		type ListedItem,
		type RoundPanelClient,
		type SentAnswer
	} from './dialogs';
	import { roundLine, sendNotice } from './round-lines';

	let {
		open = $bindable(false),
		projectId,
		versionId,
		panel,
		comments,
		items,
		onsent
	}: {
		open?: boolean;
		projectId: string;
		versionId: string;
		panel: RoundPanelClient;
		/** Every comment the page knows, to name the ids of the batch. */
		comments: ListedComment[];
		items: ListedItem[];
		/** After a send: the page refreshes its comment store and the panel. */
		onsent?: (answer: SentAnswer | null) => void;
	} = $props();

	const mutator = useMutator();
	let shown = $state<BatchShown>({ comments: [], verdicts: [] });
	let approve = $state<Record<string, boolean>>({});
	let message = $state('');
	let changedNote = $state('');

	// Each opening starts from what the panel says now.
	$effect.pre(() => {
		if (open) {
			shown = { comments: [...panel.drafts], verdicts: [...panel.verdicts] };
			approve = {};
			message = '';
			changedNote = '';
		}
	});

	const byId = $derived(new Map(comments.map((c) => [c.id, c])));
	const describe = (id: string): ListedComment => byId.get(id) ?? { id, label: 'Comment', item: '' };
	const groups = $derived.by(() => {
		const out = new Map<string, ListedComment[]>();
		for (const id of shown.comments) {
			const c = describe(id);
			out.set(c.item, [...(out.get(c.item) ?? []), c]);
		}
		return [...out.entries()];
	});
	const commented = $derived(new Set(shown.comments.map((id) => describe(id).item)));
	const approvable = $derived(items.filter((i) => !i.approved));
	const isRound = $derived(shown.comments.length > 0);
	const nothing = $derived(
		shown.comments.length === 0 && shown.verdicts.length === 0 && !Object.values(approve).some(Boolean)
	);

	async function send() {
		message = '';
		changedNote = '';
		const box: { changed: BatchShown | null } = { changed: null };
		const result = await mutator.run<SentAnswer>(
			async () => {
				const answer = await submitBatch(
					fetch,
					`/api/projects/${projectId}/versions/${versionId}/send-feedback`,
					sendPayload(shown, approve),
					'drafts'
				);
				box.changed = answer.changed;
				return answer.res;
			},
			{
				invalidate: false,
				done: (d) => (d?.number ? `Sent to the studio as round ${d.number}.` : 'Sent to the studio.')
			}
		);
		if (result.status === 'ok') {
			open = false;
			onsent?.(result.data);
		} else if (box.changed) {
			shown = box.changed;
			changedNote = 'Your team changed the drafts; check the list again.';
		} else if (result.status === 'error') {
			message = messageOf(result);
		}
	}
</script>

<Dialog bind:open title="Send feedback to the studio" size="lg" dismissible={!mutator.busy} class="send-dialog">
	{#if changedNote}
		<p class="changed" role="status">{changedNote}</p>
	{/if}
	{#if groups.length > 0}
		<h3 class="sub">Your comments ({shown.comments.length})</h3>
		{#each groups as [item, list] (item)}
			<h4 class="item">{item}</h4>
			<ul class="list">
				{#each list as c (c.id)}
					<li class:conflict={c.conflict}>
						{c.label}{#if c.conflict}<span class="flag"> · flagged as conflicting</span>{/if}
					</li>
				{/each}
			</ul>
		{/each}
	{/if}
	{#if shown.verdicts.length > 0}
		<h3 class="sub">Changes you checked ({shown.verdicts.length})</h3>
		<ul class="list">
			{#each shown.verdicts as id (id)}
				<li>Looks good: {describe(id).label}</li>
			{/each}
		</ul>
	{/if}
	{#if panel.powers.approve && approvable.length > 0}
		<fieldset class="approve">
			<legend>Approve items with this send</legend>
			{#each approvable as item (item.id)}
				<label>
					<input type="checkbox" bind:checked={approve[item.id]} />
					{item.name}{#if !commented.has(item.name)}<span class="muted">: no comments: approve?</span>{/if}
				</label>
			{/each}
		</fieldset>
	{/if}
	{#if isRound}
		<p class="round"><strong>{roundLine(panel.round_next)}</strong></p>
		<p>{sendNotice(panel.round_next)}</p>
	{/if}
	<FormMessage {message} />
	<div class="ui-dialog__actions">
		<button type="button" class="btn secondary" onclick={() => (open = false)}>Cancel</button>
		<button
			type="button"
			class="btn primary"
			aria-disabled={mutator.busy || nothing}
			onclick={() => !mutator.busy && !nothing && send()}
			data-testid="send-confirm"
		>
			Send to the studio
		</button>
	</div>
</Dialog>

<style>
	.sub {
		font-size: 1rem;
		margin: var(--space-2, 0.5rem) 0 0;
	}
	.item {
		font-size: 0.9rem;
		margin: var(--space-2, 0.5rem) 0 0;
		color: var(--muted);
	}
	.list {
		margin: 0.25rem 0;
		padding-left: 1.25rem;
	}
	.conflict .flag {
		font-weight: 600;
	}
	.changed {
		font-weight: 600;
	}
	.approve {
		display: grid;
		gap: 0.4rem;
		border: 1px solid var(--border);
		border-radius: 0.5rem;
		padding: 0.5rem 0.75rem;
	}
	.approve label {
		min-height: 44px;
		display: flex;
		align-items: center;
		gap: 0.5rem;
	}
</style>
