<!--
	Send comments to the studio (client, D2 to D9, M3, M4). Who wrote what is in the open: one's own
	comments are ticked, a colleague's only when they pressed "I'm done", a disputed one never. What stays
	behind is named. What the send costs stands beside the button, also for a late comment that joins the
	round. Sends exactly what it showed: on `batch_changed` it shows the list as it is now, on
	`round_changed` it says what it would use now, and the next press sends that.
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { NETWORK_ERROR, messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { firstName } from '$lib/project/contact';
	import { sendPayload, submitSend, type ListedComment, type RoundPanelClient, type SendAnswer, type SentAnswer } from './dialogs';
	import { count, nameList, roundCost, startTicked } from './room-rules';

	let {
		open = $bindable(false),
		projectId,
		versionId,
		panel,
		comments,
		disagreed,
		approve = [],
		unopened = [],
		studio = 'the studio',
		reread,
		onsent
	}: {
		open?: boolean;
		projectId: string;
		versionId: string;
		panel: RoundPanelClient;
		/** Every comment the page knows, to name the ids of the batch. */
		comments: ListedComment[];
		/** The ids this person disagrees with. */
		disagreed: ReadonlySet<string>;
		/** Items ticked "Approve this one", sent with the comments. */
		approve?: { id: string; name: string }[];
		/** Items this person has not opened (S3). */
		unopened?: string[];
		/** The contact's first name. */
		studio?: string;
		/** The panel as it is now, after the batch changed. */
		reread: () => Promise<RoundPanelClient | null>;
		onsent?: (answer: SentAnswer | null) => void;
	} = $props();

	const mutator = useMutator();
	/** What the dialog shows: a copy, so nothing moves under the reader. */
	let shown = $state<{ panel: RoundPanelClient; ids: string[]; verdicts: string[] } | null>(null);
	let ticks = $state<Record<string, boolean>>({});
	let joins = $state<number | null>(null);
	let next = $state({ number: 1, limit: 3, extra: false });
	let message = $state('');
	let note = $state('');
	/** The checks this send carries: the lead's, so none for someone who sends only their own. */
	let shownVerdicts = $state<string[]>([]);

	$effect.pre(() => {
		// Only an opening takes the panel: one read again behind the open dialog changes nothing here.
		const now = open;
		untrack(() => {
			if (now && !shown) show(panel, {});
			if (!now) shown = null;
		});
	});

	/** Someone who may not approve sends only their own comments (UX review 12.2; the server agrees). */
	const ownOnly = $derived(!(shown?.panel ?? panel).powers.approve);
	function show(p: RoundPanelClient, keep: Record<string, boolean>) {
		const own = !p.powers.approve;
		const mine = new Set(p.unsent.filter((u) => u.mine).flatMap((u) => u.drafts));
		const start = own ? mine : new Set(startTicked(p.unsent, disagreed));
		// When nothing would start ticked, the sender still opened this on purpose: all of it is one tick away.
		ticks = Object.fromEntries(p.drafts.map((id) => [id, own ? mine.has(id) && (keep[id] ?? true) : (keep[id] ?? start.has(id))]));
		joins = p.joins_round ?? null;
		next = p.round_next;
		shown = { panel: p, ids: [...p.drafts], verdicts: [...p.verdicts] };
		if (own) shownVerdicts = [];
		else shownVerdicts = [...p.verdicts];
		if (Object.keys(keep).length === 0) message = note = '';
	}

	const byId = $derived(new Map(comments.map((c) => [c.id, c])));
	const words = (id: string) => byId.get(id)?.body ?? 'Comment';
	const where = (id: string) => byId.get(id)?.item ?? '';
	const groups = $derived.by(() => {
		if (!shown) return [];
		const listed = shown.panel.unsent.map((u) => ({ ...u, drafts: u.drafts.filter((id) => shown!.ids.includes(id)) }));
		const known = new Set(listed.flatMap((u) => u.drafts));
		const rest = shown.ids.filter((id) => !known.has(id));
		return [
			...listed.filter((u) => u.drafts.length > 0),
			...(rest.length ? [{ name: 'your team', mine: false, count: rest.length, done: false, drafts: rest }] : [])
		];
	});
	const chosen = $derived((shown?.ids ?? []).filter((id) => ticks[id]));
	const behind = $derived([...new Set(groups.filter((g) => !g.mine && g.drafts.some((id) => !ticks[id])).map((g) => g.name))]);
	const verdicts = $derived(shownVerdicts);
	const nothing = $derived(chosen.length === 0 && verdicts.length === 0 && approve.length === 0);
	const cost = $derived(roundCost({ joins_round: joins, round_next: next }, studio));
	const title = $derived(
		(shown?.ids.length ?? 0) > 0
			? `Send ${chosen.length ? count(chosen.length, 'comment') : 'comments'} to the studio?`
			: approve.length > 0
				? `Approve ${count(approve.length, 'item')}?`
				: `Send ${count(verdicts.length, 'check')} to the studio?`
	);
	const button = $derived(
		chosen.length > 0 ? `Send ${count(chosen.length, 'comment')}` : approve.length > 0 ? `Approve ${count(approve.length, 'item')}` : 'Send'
	);

	async function send() {
		if (!shown || mutator.busy) return;
		message = note = '';
		if (nothing) {
			message = 'Tick at least one comment.';
			return;
		}
		const box: { answer: SendAnswer | null } = { answer: null };
		const payload = sendPayload({ comments: shown.ids, verdicts: shown.verdicts }, chosen, approve.map((i) => i.id), joins);
		const result = await mutator.run<SentAnswer>(
			async () => {
				box.answer = await submitSend(fetch, `/api/projects/${projectId}/versions/${versionId}/send-feedback`, payload);
				return box.answer.res;
			},
			{ invalidate: false }
		);
		if (result.status === 'ok') {
			open = false;
			onsent?.(result.data);
		} else if (box.answer?.changed) {
			const fresh = await reread();
			const list = box.answer.changed;
			if (fresh) show({ ...fresh, drafts: list.comments, verdicts: list.verdicts }, ticks);
			else if (shown) shown = { ...shown, ids: list.comments, verdicts: list.verdicts };
			note = 'Your team changed the comments. Check the list, then send again.';
		} else if (box.answer?.round) {
			const was = joins;
			joins = box.answer.round.joins_round;
			next = box.answer.round.round_next;
			note = `The studio has started on round ${was}. ${next.extra ? `This would be an extra round: ${studio} has to say yes first.` : `This would use round ${next.number} of ${next.limit}.`} Nothing was sent yet.`;
		} else if (result.status === 'error') {
			message = result.message === NETWORK_ERROR ? 'Not sent. Your comments are kept. Try again.' : messageOf(result);
		}
	}
</script>

<Dialog bind:open {title} size="md" dismissible={!mutator.busy} class="send-dialog">
	{#if note}<p class="note" role="status">{note}</p>{/if}
	{#each groups as g, gi (`${gi}:${g.name}`)}
		<section>
			<h3>
				<!-- Whole phrases with the count after ("Yours (2)"), not "By you, 2" (UI audit 23 Dec, 69). -->
				{g.mine
					? `Yours (${g.drafts.length})`
					: g.done
						? `${firstName(g.name)}'s, done (${g.drafts.length})`
						: g.name === 'your team'
							? `New from your team (${g.drafts.length})`
							: `${firstName(g.name)} is still writing (${g.drafts.length})`}
			</h3>
			<ul>
				{#each g.drafts as id (id)}
					<li>
						<label>
							<input type="checkbox" bind:checked={ticks[id]} disabled={ownOnly && !g.mine} />
							<span>
								<span class="words">{words(id)}</span>
								<span class="where">{where(id)}</span>
								{#if disagreed.has(id) && !g.mine}<span class="flag">You disagree with this one</span>{/if}
							</span>
						</label>
					</li>
				{/each}
			</ul>
		</section>
	{/each}
	{#if verdicts.length > 0}
		<section>
			<h3>{count(verdicts.length, 'change')} you said {verdicts.length === 1 ? 'looks' : 'look'} good</h3>
			<ul class="plain">{#each verdicts as id (id)}<li>{words(id)}</li>{/each}</ul>
		</section>
	{/if}
	{#if approve.length > 0}
		<section>
			<h3>Approved with this</h3>
			<ul class="plain">{#each approve as i (i.id)}<li>{i.name}</li>{/each}</ul>
		</section>
	{/if}
	{#if ownOnly && groups.some((g) => !g.mine)}
		{@const leads = shown?.panel.ready.leads ?? []}
		<p class="small" data-testid="own-only">
			You send your own comments. {leads.length ? `${nameList(leads)} ${leads.length === 1 ? 'sends' : 'send'}` : 'A client lead sends'} the rest.
		</p>
	{:else if chosen.length > 0 && behind.length > 0}
		<p class="small" data-testid="left-behind">
			{nameList(behind)} can add {behind.length === 1 ? 'the rest' : 'theirs'} to this round until the studio starts.
		</p>
	{/if}
	{#if unopened.length > 0}<p class="small" data-testid="unopened">You have not opened: {unopened.join(', ')}.</p>{/if}
	{#if chosen.length > 0}
		<p class="cost" data-testid="send-cost">
			{cost}. You can't change them after this.
			{#if joins == null && !next.extra && next.number === 1}
				<span class="where">We change what you send, then show you a new version.</span>
			{/if}
		</p>
	{/if}
	<FormMessage {message} />
	<div class="ui-dialog__actions">
		<button type="button" class="btn quiet" onclick={() => (open = false)}>Go back</button>
		<button type="button" class="btn" aria-disabled={mutator.busy ? 'true' : undefined} onclick={send} data-testid="send-confirm">
			{mutator.busy ? 'Sending' : button}
		</button>
	</div>
</Dialog>

<style>
	h3 {
		margin: var(--space-3) 0 0;
		padding-bottom: var(--space-1);
		font: var(--t-label);
		color: var(--text-2);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	li {
		border-top: 1px solid var(--border);
	}
	label {
		display: flex;
		align-items: flex-start;
		gap: var(--space-3);
		min-height: var(--hit);
		padding: var(--space-3) 0;
		color: var(--text-strong);
		cursor: pointer;
	}
	.words {
		white-space: pre-wrap;
	}
	label input {
		flex: none;
	}
	.plain li {
		padding: var(--space-2) 0;
		color: var(--text-strong);
	}
	.where,
	.flag {
		display: block;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.flag {
		color: var(--warning);
	}
	.note {
		margin: 0;
		color: var(--warning);
	}
	.small {
		margin: var(--space-3) 0 0;
		font: var(--t-label);
		font-weight: 400;
	}
	.cost {
		margin: var(--space-4) 0 0;
		color: var(--text-strong);
	}
</style>
