<!--
	The foot of the review room: one line of state and one main button chosen by it (`room-rules.ts`), and
	the dialogs it opens. It reads `GET …/versions/{vid}/round` and hands the panel to the page (`panel`).

	It reads the panel again when the comments change, when a newer version or an approval arrives, when
	the tab comes back and right before a dialog opens: a comment written a moment ago must be in the send. A dialog
	that is open keeps what it showed: the server answers `batch_changed` when that moved. Every write
	uses `invalidate: false` and then calls `onchanged`, so the player never reloads while someone writes.
-->
<script lang="ts">
	import { onDestroy, onMount, tick, untrack } from 'svelte';
	import { invalidate } from '$app/navigation';
	import { istToday } from '$lib/format';
	import { versionDueLine } from '$lib/project/review-summary';
	import { urgencyWords, type Urgency } from '$lib/urgency';
	import { answerDay } from '$lib/client/words';
	import { contactMailto, firstName } from '$lib/project/contact';
	import type { ClientContact } from '$lib/project/types';
	import { api, sendJson } from '$lib/api/client';
	import ClientSaid from '$lib/said/ClientSaid.svelte';
	import type { Subject } from '$lib/said/said';
	import { stopUploads } from '$lib/project/stop-uploads';
	import ActionBar from '$lib/ui/ActionBar.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { dismissUndo } from '$lib/ui/toast.svelte';
	import AddFiles from '$lib/upload/AddFiles.svelte';
	import type { FixOption } from '$lib/upload/add-files';
	import type { Action, MenuEntry } from '$lib/ui/types';
	import ApproveDialog from './ApproveDialog.svelte';
	import AssigneePicker from './AssigneePicker.svelte';
	import SendDialog from './SendDialog.svelte';
	import QcDialog from './QcDialog.svelte';
	import ShareDialog from './ShareDialog.svelte';
	import { QC_MESSAGES, WITHDRAWN } from './qc-rules';
	import { endedWords, goingText, stillTrue, UNDO_MESSAGES } from './share-rules';
	import { shareClock } from './share-clock.svelte';
	import { isStudioPanel, type ListedComment, type ListedItem, type RoundPanel, type RoundPanelClient, type RoundPanelStudio } from './dialogs';
	import { approveLabel, clientBar, count, notMadeText, startTicked, studioBar, type Bar, type BarButton, type Change, type StudioBarInput } from './room-rules';
	import { isStudioComment, type Comment } from './types';

	type StudioFacts = Omit<StudioBarInput, 'panel' | 'open' | 'unassigned' | 'disputed' | 'done' | 'mine' | 'mineDone' | 'currentNumber' | 'due' | 'dueOn' | 'person'>;

	let {
		projectId,
		projectName,
		versionId,
		versionLabel,
		milestoneName,
		comments,
		rawComments,
		signature = '',
		currentVersion = null,
		items,
		changes = [],
		opened = true,
		unopened = [],
		ticked = [],
		disagreed,
		studioFacts = null,
		person = null,
		people = null,
		me = '',
		panel = $bindable(null),
		contact = $bindable(null),
		dueText = $bindable(''),
		waitingRounds,
		onadd,
		onwrite,
		onchoose,
		onchanged,
		onsent,
		onrequests
	}: {
		projectId: string;
		projectName: string;
		versionId: string;
		/** "Version 3" (the client's number). */
		versionLabel: string;
		milestoneName: string;
		/** The comments the page knows, to name the batch's ids in the dialogs. */
		comments: ListedComment[];
		rawComments: Comment[];
		/** Anything else the panel depends on (the composer's state, the disputes). */
		signature?: string;
		/** The milestone's current version as the comments poll saw it (RACE-3). */
		currentVersion?: { id: string; client_number: number } | null;
		items: ListedItem[];
		changes?: Change[];
		/** Every item was opened; `unopened` names the others. */
		opened?: boolean;
		unopened?: string[];
		/** Items ticked "Approve this one" and not sent yet. */
		ticked?: { id: string; name: string }[];
		disagreed: ReadonlySet<string>;
		/** Studio: what the bar needs beyond the comments. */
		studioFacts?: StudioFacts | null;
		/** Studio: who the milestone is with, when it is one person. */
		person?: { user_id: string; name: string } | null;
		people?: { user_id: string; name: string }[] | null;
		me?: string;
		panel?: RoundPanel | null;
		contact?: ClientContact | null;
		/** The client's answer day, for the page to show at the top on a phone (UX review 11.7). */
		dueText?: string;
		/** Rounds whose comments wait for an answer to an extra round. */
		waitingRounds?: ReadonlySet<string>;
		/** "Add something?": the comment box for the whole item. */
		onadd: () => void;
		/** Note the client's words on the picture or the item ("The client said this"). */
		onwrite: () => void;
		/** Tick boxes in the list. */
		onchoose: () => void;
		/** After any write: the page refreshes its comment store. */
		onchanged?: () => void;
		onsent?: () => void;
		/** Studio: the project's open extra-round requests (rounds whose comments wait). */
		onrequests?: (requests: { id: string; label: string; round_id?: string | null }[]) => void;
	} = $props();

	const mutator = useMutator();
	let sendOpen = $state(false);
	let approveOpen = $state(false);
	let shareOpen = $state(false);
	let giveOpen = $state(false);
	/** "Give the comments to": who is picked (null: the person themselves). Picking gives nothing yet. */
	let giveTo = $state<{ user_id: string; name: string } | null>(null);
	$effect.pre(() => {
		if (!giveOpen) giveTo = null;
	});
	let qcOpen = $state(false);
	let message = $state('');
	let due = $state('');
	let dueOn = $state('');
	/** What became of a share that waited (not a refusal: said quietly). */
	let ended = $state('');
	/** The client's bar for this version (the progress page's item): its words replace the due line. */
	let barWords = $state('');
	let adder: AddFiles | undefined = $state();
	let said = $state(false);
	let saidAbout = $state<Subject | null>(null);
	function clientSaid(answer?: 'changes') {
		saidAbout = { kind: 'version', id: versionId, answer };
		said = true;
	}

	const url = $derived(`/api/projects/${encodeURIComponent(projectId)}/versions/${encodeURIComponent(versionId)}`);

	async function loadDue() {
		try {
			const res = await api(fetch, `/api/projects/${projectId}/review`);
			if (!res.ok) return;
			const body = (await res.json()) as { milestones?: Parameters<typeof versionDueLine>[0] };
			due = versionDueLine(body.milestones ?? [], versionId, istToday());
			const on = body.milestones?.find((m) => m.current_version === versionId && m.state === 'with_client')?.feedback_due_on ?? '';
			dueOn = on >= istToday() ? on : '';
		} catch {
			// Extra information: the bar works without it.
		}
	}
	onMount(() => {
		void loadDue();
		// The contact's name makes the sentences personal; without it they say "the studio".
		if (!studioFacts) {
			void api(fetch, `/api/projects/${projectId}/progress`)
				.then(async (r) => {
					if (!r.ok) return;
					const body = (await r.json()) as { contact?: ClientContact | null; needs_you?: { kind: string; version_id?: string | null; due_on?: string | null; urgency?: Urgency | null }[] };
					contact = body.contact ?? null;
					const mine = body.needs_you?.find((n) => n.kind === 'review' && n.version_id === versionId && n.urgency);
					if (mine?.urgency) barWords = [urgencyWords(mine.urgency), answerDay(mine.due_on, istToday())].filter(Boolean).join('. ');
				})
				.catch(() => {});
		}
		const back = () => {
			if (document.visibilityState === 'visible' && !busyDialog) void refresh();
		};
		document.addEventListener('visibilitychange', back);
		return () => document.removeEventListener('visibilitychange', back);
	});

	// Shared or taken back, also by somebody else: until when the client answers is read again.
	const isShared = $derived(studioFacts?.shared);
	$effect(() => {
		if (isShared) untrack(() => void loadDue());
	});

	let gone = false;
	onDestroy(() => (gone = true));
	let reads = 0;
	let applied = 0;
	export async function refresh(): Promise<RoundPanel | null> {
		const n = ++reads;
		const res = await api(fetch, `${url}/round`).catch(() => null);
		if (gone || !res?.ok || n < applied) return panel;
		const next = (await res.json()) as RoundPanel;
		if (gone || n < applied) return panel;
		applied = n;
		panel = next;
		if (isStudioPanel(next) && next.extra_pending) {
			const rq = await api(fetch, `/api/projects/${projectId}/requests`).catch(() => null);
			if (rq?.ok) onrequests?.((await rq.json()) as { id: string; label: string; round_id?: string | null }[]);
		} else onrequests?.([]);
		return next;
	}

	const busyDialog = $derived(sendOpen || approveOpen || said || qcOpen);
	const changedBy = $derived(
		`${versionId}|${currentVersion?.id}|${signature}|${comments.map((c) => `${c.id}:${c.label}`).join('|')}|${changes.map((c) => c.answer).join()}`
	);
	$effect(() => {
		void changedBy;
		if (untrack(() => busyDialog)) return;
		untrack(() => void refresh());
	});

	async function changed() {
		void loadDue();
		// The studio's facts (QC, who may share, a share that waits) hang on the version itself.
		await Promise.all([refresh(), studioFacts ? invalidate('app:versions').catch(() => {}) : null]);
		onchanged?.();
	}

	const client = $derived(panel && !isStudioPanel(panel) ? (panel as RoundPanelClient) : null);
	const studio = $derived(panel && isStudioPanel(panel) ? (panel as RoundPanelStudio) : null);
	// Approved: what an Undo would bring back can no longer be added.
	const approved = $derived(panel && !!panel.approved);
	let wasOpen = false;
	$effect(() => {
		if (approved && wasOpen) untrack(dismissUndo);
		wasOpen = approved === false;
	});
	const listed = $derived<ListedItem[]>(items.map((i) => ({ ...i, approved: !!panel?.approved_items?.includes(i.id) })));
	const studioName = $derived(contact ? firstName(contact.name) : 'the studio');
	const missing = $derived(changes.filter((c) => !c.made).map((c) => ({ id: c.id, body: c.body, item: c.declined ? `${c.item}. ${notMadeText(c)}` : c.item })));
	const WITH_STUDIO = new Set(['with_studio', 'being_changed', 'reopened']);
	/** Sent on this version and still with the studio: approving leaves them unmade (CLIENT-9). */
	const waiting = $derived(rawComments.filter((c) => !isStudioComment(c) && c.version_id === versionId && WITH_STUDIO.has(c.status)));

	const bar = $derived.by<Bar | null>(() => {
		if (client) {
			const start = startTicked(client.unsent, disagreed);
			const back = new Set(rawComments.filter((c) => c.reopens).map((c) => c.id));
			return clientBar({
				panel: client,
				contact,
				ticked: start.length,
				tickedBack: start.filter((id) => back.has(id)).length,
				withStudio: waiting.length,
				recorded: waiting.some((c) => !isStudioComment(c) && !!c.logged),
				changes,
				opened,
				itemTicks: ticked.length,
				itemsLeft: listed.filter((i) => !i.approved).length - ticked.length,
				currentNumber: currentVersion?.client_number ?? null,
				// The bar's words replace the due line while the client is asked.
				due: barWords || due
			});
		}
		if (!studio || !studioFacts) return null;
		const open = rawComments.filter(
			(c) => isStudioComment(c) && c.side === 'client' && (c.status === 'open' || c.status === 'in_progress' || c.status === 'reopened')
		);
		const s = open.filter(isStudioComment);
		const mine = s.filter((c) => !!me && c.assignee?.user_id === me);
		const f = studioFacts.qcFacts;
		return studioBar({
			...studioFacts,
			qcFacts: f && f.shared === 'waiting' && f.waitDue ? { ...f, waitText: goingText(f.waitDue, clock.now, studioFacts.company, !!f.waitMine) } : f,
			panel: studio,
			currentNumber: currentVersion?.client_number ?? null,
			open: s.length,
			unassigned: s.filter((c) => !c.assignee).length,
			disputed: s.filter((c) => !c.assignee && c.disputed).length,
			done: s.filter((c) => c.done).length,
			mine: mine.length,
			mineDone: mine.filter((c) => c.done).length,
			person: person?.name ?? null,
			due,
			dueOn
		});
	});

	/** "Which comments does this fix?" of an upload from here. A draft holds no client comments: the sheet reads those of the version the client has. */
	const fixes = $derived<FixOption[]>(
		studio
			? rawComments
					.filter(isStudioComment)
					.filter((c) => c.side === 'client' && (c.status === 'open' || c.status === 'in_progress' || c.status === 'reopened'))
					.map((c) => ({ id: c.id, number: c.number, body: c.body, done: !!c.done, waiting: !!c.round_id && !!waitingRounds?.has(c.round_id) }))
			: []
	);

	async function openSend() {
		const now = (await refresh()) as RoundPanelClient | null;
		// RACE-3: a newer version or an approval came meanwhile: the bar has just changed.
		if (now && now.is_current && !now.approved && !now.archived) sendOpen = true;
	}
	async function openApprove() {
		const now = await refresh();
		if (now && now.is_current && !now.approved && !now.archived) approveOpen = true;
	}

	async function ready() {
		message = '';
		const result = await mutator.run(() => sendJson(fetch, 'POST', `${url}/ready`), { invalidate: false });
		if (result.status === 'error') message = messageOf(result);
		await changed();
	}

	async function giveAll(user: { user_id: string; name: string }) {
		message = '';
		const ids = rawComments
			.filter((c) => isStudioComment(c) && c.side === 'client' && !c.assignee && (c.status === 'open' || c.status === 'in_progress' || c.status === 'reopened'))
			.map((c) => c.id);
		let given: string[] = [];
		const base = `/api/projects/${projectId}/comments`;
		const result = await mutator.run<{ assigned: string[]; disputed: string[] }>(
			() => sendJson(fetch, 'POST', `${base}/assign`, { comment_ids: ids, user_id: user.user_id }),
			{
				invalidate: false,
				onOk: (d) => void (given = d?.assigned ?? []),
				done: (d) =>
					`${count(d?.assigned.length ?? 0, 'comment')} given to ${user.user_id === me ? 'you' : firstName(user.name)}${d?.disputed.length ? `, ${d.disputed.length} disputed left out` : ''}`,
				undo: async () => {
					let last!: Response;
					for (const id of given) {
						last = await sendJson(fetch, 'PUT', `${base}/${id}/assignee`, { user_id: null });
						if (!last.ok) break;
					}
					await changed();
					return last;
				}
			}
		);
		if (result.status === 'error') message = messageOf(result);
		else if (result.status === 'ok') giveOpen = false;
		await changed();
	}

	// A share that waits: the countdown comes from the server's `due_at`; when the wait is over the room
	// is read again, and what happened is said in words.
	const clock = shareClock();
	const waitDue = $derived(studioFacts?.qcFacts?.shared === 'waiting' ? (studioFacts.qcFacts.waitDue ?? '') : '');
	let wasWaiting = false;
	let lastDue = '';
	let lastMine = false;
	$effect(() => {
		const waiting = !!waitDue;
		if (waiting) {
			lastDue = waitDue;
			lastMine = !!studioFacts?.qcFacts?.waitMine;
		}
		const said = endedWords({ wasWaiting, waiting, shared: !!studioFacts?.shared, due: lastDue, now: clock.now, mine: lastMine });
		ended = said || untrack(() => stillTrue(ended, !!studioFacts?.shared));
		wasWaiting = waiting;
	});
	let statusLine: HTMLElement | undefined = $state();
	/** After Undo or Withdraw the button is gone: the focus goes to the line that says what is now. */
	async function focusStatus() {
		await tick();
		statusLine?.focus();
	}
	$effect(() => {
		if (!waitDue || clock.now < Date.parse(waitDue)) return;
		// Due: the server carries it out within a few seconds; read again until it has.
		const id = setInterval(() => void changed(), 4000);
		return () => clearInterval(id);
	});
	async function undoShare() {
		message = '';
		const result = await mutator.run(() => sendJson(fetch, 'DELETE', `${url}/share`), {
			invalidate: false,
			messages: UNDO_MESSAGES,
			done: 'Not shared. The client saw nothing.'
		});
		if (result.status === 'error') message = messageOf(result);
		await changed();
		// The toast said it already.
		if (result.status === 'ok') ended = '';
		void focusStatus();
	}

	async function withdrawQc() {
		const q = studioFacts?.qcFacts?.qc;
		if (!q) return;
		const result = await mutator.run(() => sendJson(fetch, 'POST', `${url}/qc/${encodeURIComponent(q.id)}/withdraw`), {
			invalidate: false,
			messages: QC_MESSAGES,
			done: WITHDRAWN
		});
		if (result.status === 'error') message = messageOf(result);
		await changed();
		void focusStatus();
	}

	function run(key: BarButton['key']) {
		message = '';
		ended = '';
		switch (key) {
			case 'send':
				return void openSend();
			case 'approve':
				return void openApprove();
			case 'ready':
				return void ready();
			case 'add':
				return onadd();
			case 'share':
			case 'share_without':
				if (studioFacts?.shareBlocked) message = studioFacts.shareBlocked;
				else shareOpen = true;
				return;
			case 'ask':
				qcOpen = true;
				return;
			case 'withdraw':
				return void withdrawQc();
			case 'undo':
				return void undoShare();
			case 'give_all':
				if (person) return void giveAll(person);
				giveOpen = true;
				return;
			case 'choose':
				return onchoose();
			case 'said':
				return clientSaid();
			case 'record':
				return clientSaid('changes');
			case 'upload':
				return adder?.choose();
			case 'write':
				return onwrite();
			case 'stop':
				return void stopUploads(mutator, projectId, versionId, studioFacts?.uploading ?? []).then((m) => (message = m));
		}
	}
	const TESTID: Partial<Record<BarButton['key'], string>> = {
		send: 'send-feedback',
		approve: 'approve',
		ready: 'ready',
		add: 'add-something',
		share: 'share',
		share_without: 'share-without-qc',
		ask: 'ask-qc',
		withdraw: 'withdraw-qc',
		undo: 'undo-share',
		give_all: 'give-all',
		said: 'client-said',
		record: 'record-round'
	};
	function href(key: BarButton['key']): string | undefined {
		if (key === 'email' && contact) return contactMailto(contact, projectName) ?? undefined;
		if (key === 'current' && currentVersion) return `/projects/${projectId}/versions/${currentVersion.id}`;
		if (key === 'delivery') return `/projects/${projectId}/files#finals`;
		return undefined;
	}
	const action = (b: BarButton | undefined): Action | undefined =>
		b && { label: b.label, name: b.name, href: href(b.key), onclick: () => run(b.key), busy: mutator.busy && (b.key === 'ready' || b.key === 'give_all' || b.key === 'withdraw' || b.key === 'undo'), testid: TESTID[b.key], guide: b.key === 'share' ? 'share' : undefined };
	// On a phone the studio's "record a client reply" button goes into "..." beside the main button:
	// the two buttons would not both fit with names that say what they do.
	let phone = $state(false);
	const tuck = $derived(phone && !!studioFacts && !!bar?.main && bar.second?.key === 'said');
	const menu = $derived<MenuEntry[]>([...(tuck && bar?.second ? [bar.second] : []), ...(bar?.menu ?? [])].map((b) => ({ label: b.label, onselect: () => run(b.key) })));
	// UX review 11.7: on a phone the client's fixed foot is one line and the buttons; the answer day
	// goes to the top of the comments (the page shows `dueText`), what approving means to its dialog.
	const short = $derived(phone && client ? (bar?.short ?? '') : '');
	const note = $derived(short || (bar?.note ?? []).join('\n'));
	const lead = $derived(short ? [] : (bar?.lead ?? []));
	$effect(() => {
		dueText = client ? barWords || due : '';
	});
	// On a phone the bar has no room for a draft's whole state beside two buttons: it stands above the bar.
	onMount(() => {
		const q = matchMedia('(max-width: 767px)');
		const read = () => (phone = q.matches);
		read();
		q.addEventListener('change', read);
		return () => q.removeEventListener('change', read);
	});
	const above = $derived(phone && !!(bar?.main || bar?.second || bar?.menu.length) && (studioFacts ? !studioFacts.shared || note.length > 70 : note.length > 110));
</script>

{#if studio && studioFacts?.mayUpload}
	<div class="message">
		<AddFiles bind:this={adder} bare project={projectId} fromVersionId={versionId} {milestoneName} fixes={studioFacts.shared ? fixes : undefined} onadded={() => void changed()} />
	</div>
{/if}
{#if ended}<p class="message ended" role="status" data-testid="share-ended">{ended}</p>{/if}
{#if message}<div class="message"><FormMessage {message} /></div>{/if}
{#if bar}
	{#if above}<p class="message state" data-testid="review-state">{note}</p>{/if}
	{#if lead.length > 0}
		<div class="lead" data-testid="review-lead">
			{#each lead as line, i (i)}<p class:first={i === 0}>{line}</p>{/each}
		</div>
	{/if}
	<ActionBar label="Review" note={above ? undefined : note} main={action(bar.main)} second={tuck ? undefined : action(bar.second)} {menu} testid="review-actions" />
{:else}
	<ActionBar label="Review" note="Loading" testid="review-actions" />
{/if}
<!-- The state is said when it changes while someone looks (a colleague approved, a newer version came). -->
<p class="sr-only" role="status" aria-live="polite" tabindex="-1" bind:this={statusLine}>{note}</p>

{#if client}
	<SendDialog
		bind:open={sendOpen}
		{projectId}
		{versionId}
		panel={client}
		{comments}
		{disagreed}
		approve={ticked}
		{unopened}
		studio={studioName}
		reread={async () => {
			onchanged?.();
			const p = await refresh();
			return p && !isStudioPanel(p) ? p : null;
		}}
		onsent={() => {
			onsent?.();
			void changed();
		}}
	/>
	<ApproveDialog
		bind:open={approveOpen}
		{projectId}
		{versionId}
		{versionLabel}
		{milestoneName}
		label={approveLabel(changes)}
		panel={client}
		missing={[...missing, ...waiting.map((c) => ({ id: c.id, body: c.body, item: c.slot_name }))]}
		{unopened}
		{comments}
		onsend={() => void openSend()}
		onapproved={changed}
	/>
{:else if studio && studioFacts}
	<ClientSaid bind:open={said} {projectId} subject={saidAbout} invalidate={false} onrecorded={() => void changed()} />
	<ShareDialog
		bind:open={shareOpen}
		{projectId}
		{versionId}
		{milestoneName}
		company={studioFacts.company}
		items={items.map((i) => i.name)}
		name={`${milestoneName}, ${versionLabel}`}
		qc={studioFacts.qcFacts?.qc ?? null}
		required={studioFacts.qcFacts?.required ?? false}
		holdsShare={studioFacts.qcFacts?.role === 'lead'}
		onshared={() => void changed()}
	/>
	<QcDialog
		bind:open={qcOpen}
		{projectId}
		{versionId}
		about={`${milestoneName}, ${versionLabel}`}
		onasked={() => void changed()}
	/>
	<Dialog bind:open={giveOpen} title="Give the comments to" size="sm">
		<!-- One picker, then the footer as in every dialog: Cancel and the main button last (UI audit
		     23 Dec, 65). -->
		{#if people?.length}
			<div class="give">
				<!-- Picking only chooses; the main button names the result and gives (UI audit 24 Dec, ux 7). -->
				<AssigneePicker {people} label="Give them to someone else" id="give-all" nobody={false} onpick={(id) => {
					giveTo = people?.find((x) => x.user_id === id) ?? null;
				}} />
			</div>
		{/if}
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (giveOpen = false)}>Cancel</button>
			<button type="button" class="btn" data-testid="give-confirm" aria-disabled={mutator.busy ? 'true' : undefined} onclick={() => giveAll(giveTo ?? { user_id: me, name: 'me' })}
				>{giveTo && giveTo.user_id !== me ? `Give to ${firstName(giveTo.name)}` : 'Give them to me'}</button
			>
		</div>
	</Dialog>
{/if}

<style>
	.message {
		padding: 0 var(--space-4);
	}
	.state {
		margin: 0;
		padding-block: var(--space-2);
		border-top: 1px solid var(--border);
		font: var(--t-label);
		font-weight: 400;
		white-space: pre-line;
	}
	/* What a send costs, why approving waits, by when: full size, over the buttons (owner rulings 5 and 6). */
	.lead {
		display: grid;
		gap: var(--space-1);
		padding: var(--space-3) var(--space-4) 0;
		background: var(--bg);
		border-top: 1px solid var(--border);
	}
	.lead p {
		margin: 0;
		font: var(--t-body);
		color: var(--text);
	}
	.lead p.first {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.ended {
		margin: 0 0 var(--space-2);
		color: var(--text-strong);
	}
	.give {
		display: grid;
		gap: var(--space-3);
	}
</style>
