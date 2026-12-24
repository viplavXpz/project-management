<!--
	Share a draft with the client, from the review room (S1's `share-check`). It says who sees what and
	how they hear of it, warns when files are the same as in the version they have, and lists the client's
	comments with what is fixed: the ones the artist marked Done start ticked, the rest do not (M2). The
	ticks are saved, then the version is shared. When the client is still writing on the version they
	have, sharing would discard that, so it asks (RACE-3).
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import { api, sendJson } from '$lib/api/client';
	import type { components } from '$lib/api/schema';
	import { clientNotified, loadReach, loadSending, type Reach } from '$lib/notify/sending';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { count } from './room-rules';
	import type { QcView } from './qc-rules';
	import { clientDraftingSentence, goingText, needsReason, qcRequiredMessage, SHARE_MESSAGES, shareDialogLines, stillGoing } from './share-rules';
	import { serverOffset } from './share-clock.svelte';

	type Check = components['schemas']['ShareCheck'];
	type Candidate = components['schemas']['AddressCandidate'];

	let {
		open = $bindable(false),
		projectId,
		versionId,
		milestoneName,
		company,
		items,
		name = milestoneName,
		qc = null,
		required = false,
		holdsShare = true,
		onshared
	}: {
		open?: boolean;
		projectId: string;
		versionId: string;
		milestoneName: string;
		company: string;
		items: string[];
		/** "Film, Draft 2": what becomes a version. */
		name?: string;
		/** Where the check stands, whether the project wants QC, and whether the caller holds `version.share`. */
		qc?: QcView | null;
		required?: boolean;
		holdsShare?: boolean;
		onshared: () => void;
	} = $props();

	const mutator = useMutator();
	const base = $derived(`/api/projects/${projectId}/versions/${versionId}`);
	let check = $state<Check | null>(null);
	let ticks = $state<Record<string, boolean>>({});
	let told = $state('');
	/** UX 10.8: who at the client can sign in (null: not known to this reader). */
	let reach = $state<Reach | null>(null);
	const nobodyIn = $derived(!!reach && reach.active === 0 && reach.waiting.length === 0);
	let copied = $state('');
	async function copyLink() {
		const link = `${window.location.origin}/projects/${projectId}/versions/${versionId}`;
		try {
			await navigator.clipboard.writeText(link);
			copied = 'Link copied. Paste it into your message to the client.';
		} catch {
			copied = `The link could not be copied here. It is ${link}`;
		}
	}
	let message = $state('');
	let reason = $state('');
	let reasonError = $state('');
	const passed = $derived(qc?.state === 'passed');
	let offset = 0;
	const lines = $derived(
		shareDialogLines({
			name,
			company,
			checker: qc?.checker ?? null,
			passed,
			holdSeconds: check?.hold_seconds ?? 0,
			dueOn: check?.feedback_due_on ?? '',
			nextNumber: check?.becomes ?? null,
			nobodyIn
		})
	);
	const wantsReason = $derived(needsReason({ required, passed, holdsShare }));

	async function load() {
		check = null;
		message = '';
		reason = '';
		reasonError = '';
		copied = '';
		const [res, sending, people] = await Promise.all([
			api(fetch, `${base}/share-check`).catch(() => null),
			loadSending(),
			loadReach(projectId)
		]);
		reach = people;
		told = nobodyIn ? 'Send them the link yourself.' : clientNotified(sending, people);
		offset = await serverOffset();
		if (!res?.ok) {
			message = 'Could not check this version. Close this and try again.';
			return;
		}
		const c = (await res.json()) as Check;
		ticks = Object.fromEntries(
			[...c.done_comments, ...c.open_comments].map((x) => [x.comment_id, !x.waiting && (x.ticked || x.done)])
		);
		check = c;
	}
	// Only opening reads again. `load` reads the props, and a prop such as `projectId={data.id}` reads
	// the page's whole `data`: tracked, every reload of the page's data (a live hint, say a colleague
	// sharing meanwhile) would read again and wipe the typed reason and the refusal under it.
	$effect(() => {
		if (open) untrack(() => void load());
	});

	const list = $derived<Candidate[]>(check ? [...check.done_comments, ...check.open_comments].sort((a, b) => (a.number ?? 0) - (b.number ?? 0)) : []);
	const fixed = $derived(list.filter((c) => ticks[c.comment_id]).length);
	const same = $derived(check?.unchanged_files ?? []);

	/** The client gets it when the wait is over (no wait in the browser tests). */
	function goesOut(due = ''): string {
		const now = Date.now() + offset;
		return stillGoing(due, now) ? goingText(due, now, company, true) : `${company} has it now. ${told}`;
	}

	async function share(discard = false): Promise<void> {
		if (!check || mutator.busy) return;
		message = '';
		reasonError = '';
		const why = reason.trim();
		if (wantsReason && !why) {
			reasonError = 'Write a short reason.';
			return;
		}
		const result = await mutator.run<{ due_at: string }>(
			async () => {
				for (const c of list) {
					if (c.waiting || c.ticked === !!ticks[c.comment_id]) continue;
					const res = await sendJson(fetch, ticks[c.comment_id] ? 'PUT' : 'DELETE', `${base}/addresses/${c.comment_id}`);
					if (!res.ok) return res;
					c.ticked = !!ticks[c.comment_id];
				}
				return sendJson(fetch, 'POST', discard ? `${base}/share?discard_drafts=true` : `${base}/share`, wantsReason ? { reason: why } : undefined);
			},
			{ invalidate: false, messages: { ...SHARE_MESSAGES, qc_required: qcRequiredMessage(holdsShare) }, done: (d) => goesOut(d?.due_at) }
		);
		if (result.status === 'ok') {
			open = false;
			onshared();
		} else if (result.status === 'error' && result.code === 'client_drafting' && !holdsShare) {
			message = clientDraftingSentence(false);
		} else if (result.status === 'error' && result.code === 'client_drafting' && !discard) {
			const go = await confirmAction({
				title: 'The client is writing feedback',
				body: 'They have comments they have not sent yet on the version they have now. If you share this one, those unsent comments are discarded.',
				confirmLabel: 'Share and discard their comments',
				cancelLabel: 'Wait for their feedback',
				danger: true
			});
			if (go) return share(true);
			message = 'Not shared: the client is still writing feedback on the version they have now.';
		} else if (result.status === 'error') message = messageOf(result);
	}
</script>

{#snippet copyLine()}
	<!-- UX 10.8: the link is here to copy, not only in the room's "..." menu. -->
	<p class="link-line">
		<button type="button" class="btn text small" onclick={copyLink} data-testid="share-copy-link">Copy the link for the client</button>
		<span class="where" role="status">{copied}</span>
	</p>
{/snippet}

<Dialog bind:open title="Share with client" size="md" dismissible={!mutator.busy} class="share-dialog">
	{#if check}
		<p data-testid="share-what">{lines.what}</p>
		<!-- With nobody there to sign in no message goes out and no deadline runs: one block says so
		     (UI audit 23 Dec, 67; 24 Dec, no. 33). -->
		{#if !nobodyIn}
			{#if lines.deadline}<p data-testid="share-deadline">{lines.deadline}</p>{/if}
			<p class="where" data-testid="share-wait">{lines.wait}</p>
		{/if}
	{/if}
	{#if nobodyIn}
		<div class="nobody" data-testid="share-nobody">
			<p class="warn">Nobody at {company} can sign in, so nobody there can open it yet. <a href="/projects/{projectId}/people">Invite someone first?</a></p>
			<p>Once someone can, they will see {items.length > 6 ? count(items.length, 'item') : items.join(', ')}. {told}</p>
			{@render copyLine()}
		</div>
	{:else}
		<p>They will see {items.length > 6 ? count(items.length, 'item') : items.join(', ')}. {told}</p>
		{@render copyLine()}
	{/if}
	{#if check}
		{#if same.length > 0}
			<p class="warn" data-testid="unchanged">
				{#if same.length === check.items_total}
					{check.items_total === 1 ? 'The file is' : `All ${check.items_total} files are`} the same as in Version {check.compared_with}.
				{:else}
					Same as in Version {check.compared_with}: {same.map((f) => f.slot_name).join(', ')}.
				{/if}
			</p>
		{/if}
		{#if list.length > 0}
			<fieldset>
				<legend>{fixed} of {count(list.length, 'comment')} fixed in this version</legend>
				{#each list as c (c.comment_id)}
					<label>
						<input type="checkbox" bind:checked={ticks[c.comment_id]} disabled={c.waiting} />
						<span>{c.number ? `${c.number}. ` : ''}{c.body}<span class="where">{c.slot_name}{c.waiting ? ', waits for an answer to the extra round' : c.done ? ', done' : ''}</span></span>
					</label>
				{/each}
			</fieldset>
			<p class="where">They read which ones are fixed. The others stay open.</p>
		{/if}
	{:else if !message}
		<p role="status">Checking the files and comments</p>
	{/if}
	{#if wantsReason}
		<div class="why">
			<label for="share-reason-{versionId}">Why without QC?</label>
			<textarea id="share-reason-{versionId}" class="input" rows="2" maxlength="300" bind:value={reason} data-testid="share-reason"></textarea>
			<p class="where">It stays in the history. The client never sees it.</p>
			<FormMessage message={reasonError} />
		</div>
	{/if}
	<FormMessage {message} />
	<div class="ui-dialog__actions">
		<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
		<button type="button" class="btn" aria-disabled={!check || mutator.busy ? 'true' : undefined} onclick={() => share()} data-testid="share-confirm" data-guide="share-confirm">
			{mutator.busy ? 'Sharing' : wantsReason ? 'Share without QC' : qc?.state === 'needs_work' ? 'Share anyway' : 'Share with client'}
		</button>
	</div>
</Dialog>

<style>
	p {
		margin: 0 0 var(--space-3);
	}
	.warn {
		color: var(--warning);
	}
	/* One block: the warning, what they will see, the link; a mark down its edge, no box. */
	.nobody {
		margin: 0 0 var(--space-3);
		padding-left: var(--space-3);
		border-left: 2px solid var(--warning);
	}
	.nobody > :last-child {
		margin-bottom: 0;
	}
	/* The text button starts on the text's edge, not indented by its padding. */
	.link-line .btn {
		padding-inline: 0;
	}
	.link-line {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0 var(--space-3);
	}
	fieldset {
		margin: 0 0 var(--space-2);
		padding: 0;
		border: 0;
		max-height: 45dvh;
		overflow-y: auto;
	}
	legend {
		padding: 0 0 var(--space-1);
		font: var(--t-strong);
		color: var(--text-strong);
	}
	label {
		display: flex;
		gap: var(--space-3);
		min-height: var(--hit);
		padding: var(--space-2) 0;
		border-top: 1px solid var(--border);
		color: var(--text-strong);
	}
	label input {
		flex: none;
		margin-top: 3px;
	}
	.why {
		display: grid;
		gap: var(--space-2);
		margin-bottom: var(--space-3);
	}
	.where {
		display: block;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
</style>
