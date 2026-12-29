<script lang="ts">
	/**
	 * Activity (16 Dec 2026, design D; owner: one list, the Calls, WhatsApp and Email tabs gone):
	 * the box (Note · WhatsApp · Email), then everything that happened with the lead, newest
	 * first, by day, with filters. The outcome card, when open, takes the top (`outcome`).
	 *
	 * The history's first page comes with the page; the WhatsApp thread, the email threads and the
	 * calls (for Play) are read here, and again on a live hint about this lead or when the tab
	 * comes back into view. "Show older" reads the next page of each source that has more; the
	 * list stops at the oldest moment every source has reached, so it never skips a gap.
	 *
	 * Messages and emails are bubbles, theirs on the left and ours on the right; three or more
	 * WhatsApp messages in a row fold into one block showing the last three (owner, 17 Dec).
	 *
	 * One design for every entry (owner, 17 Dec): a round icon, who or what in bold, the time on
	 * the far side, the words in a card, then the entry's own buttons (Play, Reply, Retry, Show
	 * all, Edit). Theirs sit left, ours right with the icon on our side; notes, calls and changes
	 * span the column. The filter is one "Show" list: the channel names are on screen once, on
	 * the box's Note · WhatsApp · Email row.
	 */
	import type { Snippet } from 'svelte';
	import { onMount, untrack } from 'svelte';
	import { page } from '$app/state';
	import { api, sendJson } from '$lib/api/client';
	import { STUDIO_ZONE, currentZone, formatInstant, clockAt } from '$lib/format';
	import { onLive } from '$lib/live/connection.svelte';
	import LinkedText from '$lib/sales/google/LinkedText.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { CHECK, MORE, PLAY } from '$lib/ui/icons';
	import { createMutator } from '$lib/ui/mutate.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { personCalls, recordingUrl, type PersonCall } from '../calls/api';
	import type { EmailView } from '../google/types';
	import { refusalText, sendQueue } from '../whatsapp/composer';
	import { newestSeen } from '../whatsapp/window';
	import type { WaMessage, WaThread } from '../whatsapp/types';
	import {
		ACTIVITY_ICON,
		FILTERS,
		applyFilter,
		filterOptions,
		byDay,
		countByGroup,
		foldRuns,
		runShown,
		horizonOf,
		keepOlder,
		mergeActivity,
		readOlder,
		RUN_SHOW,
		recordings,
		type OlderReaders,
		type ActivityFilter,
		type ActivityItem,
		type ComposeMode,
		type WaPhase
	} from './activity';
	import ActivityComposer from './ActivityComposer.svelte';
	import FailedMessage from '../whatsapp/FailedMessage.svelte';
	import { deleteQuestion, editableText, entryActions } from './entry-edits';
	import { PEOPLE_MESSAGES } from './messages';
	import { firstName, talkText } from './brief';
	import type { PersonDetail, TimelineItem, TimelinePage } from './types';

	let {
		person,
		timeline,
		mode = $bindable('note'),
		threadId = $bindable(null),
		focusBox = false,
		followUp = false,
		waOff = '',
		emailOff = '',
		calls: callsFirst = false,
		outcome,
		onchanged,
		onchange,
		onactiondone
	}: {
		person: PersonDetail;
		/** The history's first page, as the page loaded it. */
		timeline: TimelinePage;
		mode?: ComposeMode;
		threadId?: string | null;
		/** Put the focus in the box (WhatsApp from the number menu, "WhatsApp instead"). */
		focusBox?: boolean;
		/** Open Email with the follow-up template (a due Email next action). */
		followUp?: boolean;
		waOff?: string;
		emailOff?: string;
		/** Open on the Calls filter (`?tab=calls`, the old Calls tab's address). */
		calls?: boolean;
		/** The outcome card, drawn at the top while it is open. */
		outcome?: Snippet;
		/** An entry was edited or deleted: read the page again. */
		onchanged: () => void;
		/** "Change" on your latest outcome. */
		onchange: (i: TimelineItem) => void;
		/** A message or an email did the lead's due next action: ask "What next?". */
		onactiondone: () => void;
	} = $props();

	const personId = $derived(person.id);
	// The server draws the list in the studio's zone; the first draw in the browser matches it,
	// or the days (the list's keys) differ from the server's on hydration. The viewer's own zone
	// follows a moment later, in a task of its own: on a phone the page swaps this list out in
	// the same moment it mounts, and re-keying the days in that same update broke the page
	// (seen between 18:30 and 24:00 UTC, when the viewer's day is not India's).
	let mounted = $state(false);
	onMount(() => {
		const t = setTimeout(() => (mounted = true), 0);
		return () => clearTimeout(t);
	});
	const zone = $derived(mounted ? currentZone() : STUDIO_ZONE);

	// ---- The history: the page's first page, then older pages on request.
	let older = $state<TimelineItem[]>([]);
	let before = $state<string | null>(null);
	let loadingOlder = $state(false);
	// A new lead starts from its first page; the same lead read again (a live hint, an edit, the
	// rep's own note) keeps the older pages shown (`keepOlder`).
	let olderOf = '';
	let firstShown: TimelineItem[] = [];
	/** Entries just saved by this person on this lead: each shows "Saved" for a moment. */
	let saved = $state<string[]>([]);
	const SAVED_MS = 6000;
	function markSaved(now: TimelineItem[], was: TimelineItem[]) {
		const had = new Set(was.map((e) => e.id));
		const newest = was[0]?.at ?? '';
		const ids = now.filter((e) => !had.has(e.id) && e.mine && ['note', 'status', 'call'].includes(e.kind) && e.at >= newest).map((e) => e.id);
		if (!ids.length) return;
		saved = [...saved, ...ids];
		setTimeout(() => (saved = saved.filter((x) => !ids.includes(x))), SAVED_MS);
	}
	$effect(() => {
		const page = timeline;
		const id = personId;
		untrack(() => {
			if (id === olderOf) markSaved(page.items, firstShown);
			if (id !== olderOf) {
				older = [];
				before = page.next_before;
			} else {
				({ older, before } = keepOlder(page, firstShown, older, before));
			}
			olderOf = id;
			firstShown = page.items;
		});
	});
	const entries = $derived([...timeline.items, ...older]);

	// ---- WhatsApp.
	const WA_PAGE = 50;
	let wa = $state<WaThread | null>(null);
	let waPhase = $state<WaPhase>('loading');
	let waMore = $state(false);
	let waSending = $state(false);
	/** The template on its way now: only its Send says "Sending…" (owner, 17 Dec). */
	let waSendingTemplate = $state<string | null>(null);
	let waProblem = $state('');
	// One send at a time, in the order asked: the other templates stay pressable while one goes,
	// and a second send waits for the first instead of being dropped.
	const waQueue = sendQueue();

	async function loadWa() {
		const id = personId;
		try {
			const res = await api(fetch, `/api/sales/whatsapp/${id}?limit=${WA_PAGE}`);
			if (id !== personId) return;
			if (res.status === 404) return void (waPhase = 'gone');
			if (res.status === 409) return void (waPhase = 'claim');
			if (!res.ok) throw new Error('thread');
			const t = (await res.json()) as WaThread;
			// Keep the older pages already shown; the first page is replaced by the fresh one.
			const fresh = new Set(t.messages.map((m) => m.id));
			const oldest = t.messages[t.messages.length - 1];
			const kept = (wa?.messages ?? []).filter((m) => !fresh.has(m.id) && (!oldest || m.at <= oldest.at));
			wa = { ...t, messages: [...t.messages, ...kept] };
			waMore = t.messages.length === WA_PAGE || kept.length > 0;
			waPhase = 'ready';
		} catch {
			if (!wa) waPhase = 'failed';
		}
	}

	const postWa = (body: { text?: string; template?: string }): Promise<boolean> => waQueue(() => postWaNow(body));
	async function postWaNow(body: { text?: string; template?: string }): Promise<boolean> {
		if (!wa) return false;
		waSending = true;
		waSendingTemplate = body.template ?? null;
		waProblem = '';
		try {
			const res = await sendJson(fetch, 'POST', `/api/sales/whatsapp/${personId}/send`, { ...body, seen_at: newestSeen(wa.messages) ?? undefined });
			if (res.ok) {
				const sent = (await res.clone().json().catch(() => ({}))) as { next_action_cleared?: boolean };
				await loadWa();
				onchanged();
				if (sent.next_action_cleared) onactiondone();
				return true;
			}
			const j = (await res.json().catch(() => ({}))) as { code?: string; message?: string };
			waProblem = refusalText(j.code, j.message);
			// A refusal by WhatsApp is kept in the thread as a message that did not go.
			if (res.status === 502) await loadWa();
			return false;
		} catch {
			waProblem = 'We could not send that. Check your connection and try again.';
			return false;
		} finally {
			waSending = false;
			waSendingTemplate = null;
		}
	}
	// Retry waits for its send, so the row stays grey meanwhile and a double press sends once (4.3).
	// A refusal is said under the row itself (round 7, 4.6): the composer may be on Note or Email,
	// or folded, where its WhatsApp line would never show.
	async function retryWa(m: WaMessage): Promise<string> {
		const ok = await (m.template ? postWa({ template: m.template }) : postWa({ text: m.body }));
		if (ok) return '';
		const why = waProblem || 'WhatsApp did not take it. Try again later.';
		waProblem = '';
		return why;
	}

	// ---- Email.
	let email = $state<EmailView | null>(null);
	let emailFailed = $state('');
	async function loadEmail() {
		const id = personId;
		try {
			const res = await api(fetch, `/api/sales/email/${id}`);
			if (id !== personId) return;
			if (!res.ok) {
				emailFailed = res.status === 404 ? 'This lead is not in your list.' : 'Email could not be loaded. Try again.';
				return;
			}
			emailFailed = '';
			email = (await res.json()) as EmailView;
		} catch {
			emailFailed = 'Email could not be loaded. Check your connection and try again.';
		}
	}

	// ---- Calls, for Play.
	let calls = $state<PersonCall[]>([]);
	async function loadCalls() {
		const id = personId;
		const p = await personCalls(id);
		if (p && id === personId) calls = p.calls;
	}
	const recs = $derived(recordings(calls));
	const talk = $derived(new Map(calls.map((c) => [c.id, c.talk_s ?? null])));
	let playing = $state<{ id: string; url: string } | null>(null);
	async function play(id: string) {
		const url = await recordingUrl(id);
		if (!url) {
			toast('The recording could not be opened.', 'error');
			return;
		}
		playing = { id, url };
	}

	function loadAll() {
		void loadWa();
		void loadEmail();
		void loadCalls();
	}

	// A new lead starts clean.
	$effect(() => {
		void personId;
		untrack(() => {
			wa = null;
			waPhase = 'loading';
			waProblem = '';
			email = null;
			emailFailed = '';
			calls = [];
			playing = null;
			openRuns = new Set();
			filter = callsFirst ? 'calls' : 'all';
			loadAll();
		});
	});
	onMount(() => {
		const visible = () => {
			if (document.visibilityState === 'visible') loadAll();
		};
		document.addEventListener('visibilitychange', visible);
		const stopPerson = onLive(['sales_person'], (changes, reset) => {
			if (reset || changes.some((c) => c.s === personId)) loadAll();
		});
		const stopCalls = onLive(['sales_calls'], () => void loadCalls());
		return () => {
			document.removeEventListener('visibilitychange', visible);
			stopPerson();
			stopCalls();
		};
	});

	// "Show older": the next page of the history and of the WhatsApp thread. A page that comes
	// back after the page moved to another lead is dropped (`readOlder`).
	const olderReaders: OlderReaders = {
		timeline: async (id, from) => {
			const res = await api(fetch, `/api/sales/people/${id}/timeline?limit=30&before=${encodeURIComponent(from)}`);
			return res.ok ? ((await res.json()) as TimelinePage) : null;
		},
		whatsapp: async (id, from) => {
			const res = await api(fetch, `/api/sales/whatsapp/${id}?limit=${WA_PAGE}&before=${from}`);
			return res.ok ? ((await res.json()) as WaThread) : null;
		}
	};
	async function showOlder() {
		if (loadingOlder) return;
		const id = personId;
		loadingOlder = true;
		try {
			const waBefore = waMore ? (wa?.messages[wa.messages.length - 1]?.id ?? null) : null;
			const got = await readOlder(id, () => personId, { before, waBefore }, olderReaders);
			if (id !== personId) return;
			if (got.timeline) {
				older = [...older, ...got.timeline.items];
				before = got.timeline.next_before;
			}
			// The thread may have been read again (or reset) meanwhile: add to what is there now.
			if (got.whatsapp && wa) {
				wa = { ...wa, messages: [...wa.messages, ...got.whatsapp.messages] };
				waMore = got.whatsapp.messages.length === WA_PAGE;
			}
		} finally {
			loadingOlder = false;
		}
	}

	// ---- The list.
	let filter = $state<ActivityFilter>('all');
	// The list follows the box (owner, 29 Dec; before, 17 Dec, the two were apart): on WhatsApp or
	// Email it shows that channel only, so what is being answered sits under the box. "Show
	// everything" is one click away; Note shows everything.
	let lastMode: ComposeMode = 'note';
	$effect(() => {
		const m = mode;
		const off = m === 'whatsapp' ? waOff : m === 'email' ? emailOff : '';
		void personId;
		untrack(() => {
			if (m !== 'note' && !off) filter = m;
			else if (lastMode !== 'note') filter = 'all';
			lastMode = m;
		});
	});
	const CHANNEL_ONLY: Partial<Record<ActivityFilter, string>> = { whatsapp: 'WhatsApp messages', email: 'email' };
	const horizon = $derived(
		horizonOf([
			{ oldest: entries[entries.length - 1]?.at ?? null, more: before !== null },
			{ oldest: wa?.messages[wa.messages.length - 1]?.at ?? null, more: waMore }
		])
	);
	const all = $derived(
		mergeActivity({
			entries,
			whatsapp: wa?.messages ?? [],
			threads: email?.threads ?? [],
			name: person.name,
			triesMax: person.tries_max,
			me: (page.data.me as { user_id?: string } | undefined)?.user_id ?? null,
			horizon
		})
	);
	const counts = $derived(countByGroup(all));
	// Each day's rows, long WhatsApp runs folded (a block never spans two days).
	const days = $derived(byDay(applyFilter(all, filter), zone).map((d) => ({ ...d, rows: foldRuns(d.items) })));
	// The runs opened with "Show all", by their first message: they stay open across a live reload.
	let openRuns = $state<Set<string>>(new Set());
	function toggleRun(key: string) {
		const next = new Set(openRuns);
		if (next.has(key)) next.delete(key);
		else next.add(key);
		openRuns = next;
	}
	const runId = (key: string) => `run-${key.replace(/[^a-zA-Z0-9-]/g, '-')}`;
	const more = $derived(before !== null || waMore);

	const ICON = ACTIVITY_ICON;
	const showOptions = $derived(filterOptions(counts));

	// ---- Editing your own entries (CRM feedback, 14 Dec).
	const mutator = createMutator();
	let open = $state<string | null>(null);
	let editing = $state<string | null>(null);
	let asking = $state<string | null>(null);
	let text = $state('');
	let expanded = $state<Set<string>>(new Set());
	const MESSAGES = {
		...PEOPLE_MESSAGES,
		not_your_entry: 'Only the person who wrote this can change it.',
		cannot_edit: 'This can no longer be changed: something happened on this lead since.',
		real_call: 'This call really rang, so it stays. Change its outcome instead.',
		empty_note: 'Write something, or delete it instead.'
	};
	function startEdit(i: TimelineItem) {
		open = null;
		asking = null;
		editing = i.id;
		text = editableText(i);
	}
	async function saveEdit(i: TimelineItem) {
		const r = await mutator.run(() => sendJson(fetch, 'PATCH', `/api/sales/timeline/${i.id}`, { text: text.trim() }), {
			done: 'Saved',
			messages: MESSAGES,
			invalidate: false
		});
		if (r.status === 'ok') {
			editing = null;
			// An older entry is not read again with the first page: show the new words here.
			const words = text.trim();
			older = older.map((e) =>
				e.id !== i.id ? e : e.kind === 'note' ? { ...e, summary: words } : { ...e, data: { ...e.data, remark: words } }
			);
			onchanged();
		}
	}
	async function remove(i: TimelineItem) {
		const r = await mutator.run(() => sendJson(fetch, 'DELETE', `/api/sales/timeline/${i.id}`), {
			done: i.kind === 'note' ? 'Note deleted' : 'Outcome deleted',
			messages: MESSAGES,
			invalidate: false
		});
		asking = null;
		if (r.status === 'ok') {
			older = older.filter((e) => e.id !== i.id);
			onchanged();
		}
	}
	function toggle(key: string) {
		const next = new Set(expanded);
		if (next.has(key)) next.delete(key);
		else next.add(key);
		expanded = next;
	}
	function reply(i: ActivityItem) {
		threadId = i.threadId;
		mode = 'email';
	}
	const isLong = (i: ActivityItem) => i.group === 'email' && i.body.length > 180;
	/** A message's bold words: who wrote it ("Ankit", "You", "Priya"), else what it is. */
	const msgTitle = (i: ActivityItem) => i.by || i.title;
	/** After who wrote it: a WhatsApp's template and ticks; an email says it is one. */
	function msgDetail(i: ActivityItem): string {
		if (i.group === 'whatsapp') return i.detail;
		if (!i.by) return '';
		return i.title === 'Brochure sent' ? 'Brochure sent' : 'Email';
	}
	const canReply = (i: ActivityItem) => !!i.threadId && !!email?.can_send && i.side === 'theirs';
</script>

{#snippet row(i: ActivityItem)}
	{#if i.side}
		<!-- A message or an email: a bubble on its writer's side, theirs left, ours right. -->
		<li class="entry" data-side={i.side} data-kind={i.group} data-testid="activity-item">
			<div class="col">
				<div class="eh">
					<span class="ic" aria-hidden="true"><Icon path={ICON[i.icon]} size={14} /></span>
					<span class="ti"><span class="sr">{i.title}: </span>{msgTitle(i)}{#if msgDetail(i)}<span class="de" aria-hidden={i.group === 'email' ? 'true' : undefined}>{` · ${msgDetail(i)}`}</span>{/if}</span>
					<span class="wh num" title={formatInstant(i.at)}>{clockAt(i.at, zone)}</span>
				</div>
				<div class="card" data-testid={i.wa ? 'wa-message' : 'email-message'}>
					{#if i.group === 'email' && i.detail}
						<span class="sub">{i.detail}</span>
					{/if}
					{#if i.wa?.media}
						{#if i.wa.media.content_type.startsWith('image/')}
							<a href="/api/sales/whatsapp/media/{i.wa.media.id}" target="_blank" rel="noopener"
								><img class="pic" src="/api/sales/whatsapp/media/{i.wa.media.id}" alt={i.body || 'Picture sent on WhatsApp'} loading="lazy" /></a
							>
						{:else}
							<a class="file" href="/api/sales/whatsapp/media/{i.wa.media.id}" target="_blank" rel="noopener">{i.wa.media.file_name}</a>
						{/if}
					{/if}
					{#if i.body}
						<!-- Our own emails show their links as the reader sees them. -->
						<span class="text" class:clamp={isLong(i) && !expanded.has(i.key)}>{#if i.group === 'email' && i.side !== 'theirs'}<LinkedText text={i.body} skipQuoted />{:else}{i.body}{/if}</span>
					{/if}
				</div>
				{#if isLong(i) || canReply(i)}
					<div class="acts">
						{#if isLong(i)}
							<button type="button" class="btn text small" onclick={() => toggle(i.key)}>{expanded.has(i.key) ? 'Show less' : 'Show all'}</button>
						{/if}
						{#if canReply(i)}
							<button type="button" class="btn text small" onclick={() => reply(i)} data-testid="email-reply">Reply</button>
						{/if}
					</div>
				{/if}
				{#if i.wa?.status === 'failed'}
					<!-- The shared row (round 6, 4.3): "Send again?" first when it may have gone. -->
					<div class="acts">
						<FailedMessage message={i.wa} busy={waSending} onretry={retryWa} messageBox={() => document.getElementById('wa-text')} />
					</div>
				{/if}
			</div>
		</li>
	{:else}
		{@const can = i.entry ? entryActions(i.entry) : null}
		{@const rec = i.callId ? recs.get(i.callId) : undefined}
		<!-- A call, a note, a change: the same anatomy, across the column. -->
		<li class="entry" data-side="none" data-kind={i.group} data-testid={i.entry ? 'timeline-entry' : 'activity-item'}>
			<div class="col">
				<div class="eh">
					<span class="ic" aria-hidden="true"><Icon path={ICON[i.icon]} size={14} /></span>
					<span class="ti">{i.title}{#if i.callId && i.title === 'Answered' && talkText(talk.get(i.callId))}<span class="de">{` · ${talkText(talk.get(i.callId))}`}</span>{/if}{#if i.detail}<span class="de">{` · ${i.detail}`}</span>{/if}{#if i.entry?.edited}<span class="de">{' (edited)'}</span>{/if}</span>
					{#if i.entry && saved.includes(i.entry.id)}
						<span class="saved" role="status" data-testid="entry-saved"><Icon path={CHECK} size={14} />Saved</span>
					{/if}
					<span class="wh num" title={formatInstant(i.at)}>{#if i.who}{`${firstName(i.who)} · `}{/if}{clockAt(i.at, zone)}</span>
					{#if can && (can.editText || can.change || can.delete) && editing !== i.entry?.id}
						<button
							type="button"
							class="btn icon more"
							aria-label="More for this entry"
							aria-expanded={open === i.entry?.id}
							onclick={() => (open = open === i.entry?.id ? null : (i.entry?.id ?? null))}
							data-testid="entry-more"><Icon path={MORE} size={16} /></button
						>
					{/if}
				</div>
				{#if i.entry && editing === i.entry.id}
					{@const e = i.entry}
					<div class="edit">
						<textarea class="input" rows="2" maxlength="4000" bind:value={text} aria-label="Edit the note" data-testid="entry-edit-text"></textarea>
						<div class="acts">
							<button type="button" class="btn quiet small" aria-disabled={mutator.busy ? 'true' : undefined} onclick={() => saveEdit(e)} data-testid="entry-edit-save">Save</button>
							<button type="button" class="btn text small" onclick={() => (editing = null)}>Cancel</button>
						</div>
					</div>
				{:else if i.body}
					<div class="card"><span class="text">{i.body}</span></div>
				{/if}
				{#if i.callId && rec === 'ready' && !(i.entry && editing === i.entry.id)}
					<div class="acts">
						{#if playing?.id === i.callId}
							<!-- svelte-ignore a11y_media_has_caption -->
							<audio controls autoplay src={playing.url} data-testid="call-recording"></audio>
						{:else}
							<button type="button" class="btn text small play" onclick={() => i.callId && play(i.callId)} data-testid="call-play"
								><Icon path={PLAY} size={14} />Play</button
							>
						{/if}
					</div>
				{/if}
				{#if i.entry && open === i.entry.id && can}
					{@const e = i.entry}
					<div class="acts" role="group" aria-label="This entry">
						{#if can.editText}<button type="button" class="btn quiet small" onclick={() => startEdit(e)} data-testid="entry-edit">{e.kind === 'note' ? 'Edit' : 'Edit note'}</button>{/if}
						{#if can.change}<button type="button" class="btn quiet small" onclick={() => { open = null; onchange(e); }} data-testid="entry-change">Change</button>{/if}
						{#if can.delete}<button type="button" class="btn quiet small danger" onclick={() => { open = null; asking = e.id; }} data-testid="entry-delete">Delete</button>{/if}
					</div>
				{/if}
				{#if i.entry && asking === i.entry.id}
					{@const e = i.entry}
					<div class="acts ask" role="alertdialog" aria-label={deleteQuestion(e)}>
						<span>{deleteQuestion(e)}</span>
						<button type="button" class="btn small danger" aria-disabled={mutator.busy ? 'true' : undefined} onclick={() => remove(e)} data-testid="entry-delete-yes">Delete</button>
						<button type="button" class="btn quiet small" onclick={() => (asking = null)}>Cancel</button>
					</div>
				{/if}
			</div>
		</li>
	{/if}
{/snippet}

<section class="activity" aria-labelledby="activity-h" data-testid="activity">
	{#if outcome}
		<!-- After a call the outcome takes the top of Activity; the brief stays in view beside it. -->
		{@render outcome()}
	{/if}
	<div class="head">
		<h2 id="activity-h">Activity</h2>
		<!-- Filtering what you see: one list, named Show. Choosing what to write is the box's row. -->
		<div class="show">
			<label for="activity-show">Show</label>
			<Select
				id="activity-show"
				bind:value={() => filter, (v) => (filter = (v || 'all') as ActivityFilter)}
				options={showOptions}
				testid="activity-filter"
			/>
		</div>
	</div>
	<!-- While the outcome card is open the note's box folds away (the card has its own Note), so it
	     never peeks out under the card's foot as the page scrolls (round 5, 8.9). Only the box folds:
	     the Note · WhatsApp · Email switch stays, and keeps focus (round 6, 4.5). It stays mounted,
	     so a half-written note is kept; WhatsApp and Email (WhatsApp instead, Email the brochure)
	     still show. -->
	<div class="composer" class:folded={!!outcome && mode === 'note'} data-testid="activity-composer-wrap">
	<ActivityComposer
		personId={person.id}
		leadName={person.name}
		bind:mode
		bind:threadId
		{wa}
		{waPhase}
		{waSending}
		{waSendingTemplate}
		{waProblem}
		{waOff}
		onwasend={(t) => postWa({ text: t })}
		onwatemplate={(name) => postWa({ template: name })}
		onwaretry={loadWa}
		{email}
		{emailFailed}
		{emailOff}
		{followUp}
		autofocus={focusBox}
		onemailsent={(done) => {
			void loadEmail();
			onchanged();
			if (done) onactiondone();
		}}
	/>
	{#if outcome && mode === 'note'}
		<!-- Folded, "Note" stays pressed: say where the note goes meanwhile (round 7, 4.9). -->
		<p class="folded-line" data-testid="composer-folded">Your note is kept. Use the note in the outcome form while it is open.</p>
	{/if}
	</div>

	{#if filter === mode && CHANNEL_ONLY[filter] && days.length > 0}
		<p class="only" data-testid="activity-only">
			Only {CHANNEL_ONLY[filter]} shown.
			<button type="button" class="btn text small" onclick={() => (filter = 'all')}>Show everything</button>
		</p>
	{/if}

	{#if days.length === 0}
		<EmptyState
			testid="timeline-empty"
			line={filter === 'all' ? 'Nothing yet. Add a note after your next call.' : `No ${CHANNEL_ONLY[filter] ?? FILTERS.find((f) => f.value === filter)?.label.toLowerCase()} yet.`}
			action={filter === 'all' ? undefined : { label: 'Show everything', onclick: () => (filter = 'all') }}
		/>
	{:else}
		<ol class="feed" data-testid="timeline">
			{#each days as d (d.day)}
				<li class="day" data-testid="activity-day">{d.heading}</li>
				{#each d.rows as r (r.type === 'item' ? r.item.key : r.key)}
					{#if r.type === 'item'}
						{@render row(r.item)}
					{:else}
						{@const isOpen = openRuns.has(r.key)}
						<!-- Three or more WhatsApp messages in a row: one block, the last three shown. -->
						<li class="entry run" data-side="none" data-kind="whatsapp" data-testid="activity-run">
							<div class="col">
								<p class="eh" id="{runId(r.key)}-h">
									<span class="ic" aria-hidden="true"><Icon path={ICON.whatsapp} size={14} /></span>
									<span class="ti">WhatsApp · {r.items.length} messages</span>
								</p>
								<ol class="run-items" id={runId(r.key)} aria-labelledby="{runId(r.key)}-h">
									{#each runShown(r, openRuns) as i (i.key)}
										{@render row(i)}
									{/each}
								</ol>
								{#if r.items.length > RUN_SHOW}
									<div class="acts">
										<button
											type="button"
											class="btn text small"
											aria-expanded={isOpen}
											aria-controls={runId(r.key)}
											onclick={() => toggleRun(r.key)}
											data-testid="activity-run-toggle">{isOpen ? 'Show fewer' : `Show all ${r.items.length} messages`}</button
										>
									</div>
								{/if}
							</div>
						</li>
					{/if}
				{/each}
			{/each}
		</ol>
	{/if}
	{#if more}
		<button type="button" class="btn quiet small older" aria-disabled={loadingOlder} onclick={showOlder} data-testid="activity-older">{loadingOlder ? 'Loading…' : 'Show older'}</button>
	{/if}
</section>

<style>
	.activity {
		min-width: 0;
		display: grid;
		align-content: start;
		gap: var(--space-2);
	}
	.head {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
		min-height: var(--hit);
	}
	h2 {
		margin: 0;
		font: var(--t-strong);
		white-space: nowrap;
	}
	.show {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		margin-left: auto;
		font: var(--t-label);
		color: var(--text-2);
	}
	.show :global(.ui-field) {
		width: 11.5rem;
		min-height: var(--hit-s);
		padding: 0 10px 0 12px;
		font: var(--t-label);
	}

	/* ---- One anatomy for every entry (owner, 17 Dec). Icon 24 px + 8 px gap: cards and
	   buttons line up 32 px in, under the words. */
	/* Folded: the note's box and its "Not sent to …" line go; the switch row stays (4.5). */
	.composer.folded :global([data-testid='activity-composer'] > .body),
	.composer.folded :global([data-testid='compose-where']) {
		display: none;
	}
	.only {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-1) var(--space-2);
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.folded-line {
		margin: var(--space-1) 0 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	.feed {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-3);
	}
	.day {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		padding-top: var(--space-2);
		font: var(--t-tiny);
		color: var(--text-2);
	}
	.day::after {
		content: '';
		flex: 1;
		height: 1px;
		background: var(--border);
	}
	.entry {
		display: flex;
		min-width: 0;
	}
	.entry[data-side='ours'] {
		justify-content: flex-end;
	}
	.col {
		display: grid;
		gap: var(--space-1);
		width: 100%;
		min-width: 0;
	}
	/* A message's head runs across the column, so its time stands at the right edge like every other
	   entry's (round 5, 8.12: "Sana 05:38" had it beside the name); the words stay as wide as they
	   are, up to most of the column. */
	.entry:is([data-side='ours'], [data-side='theirs']) > .col > .card {
		max-width: min(80%, calc(100% - 32px));
	}
	.eh {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-width: 0;
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	.entry[data-side='ours'] > .col > .eh {
		justify-content: flex-end;
	}
	.ic {
		width: 24px;
		height: 24px;
		flex: none;
		border-radius: 50%;
		background: var(--surface-2);
		color: var(--text-2);
		display: flex;
		align-items: center;
		justify-content: center;
	}
	.ti {
		min-width: 0;
		color: var(--text-strong);
		font-weight: 600;
		overflow-wrap: anywhere;
	}
	.de {
		font-weight: 400;
		color: var(--text);
	}
	.saved {
		display: inline-flex;
		align-items: center;
		gap: 2px;
		font: var(--t-tiny);
		color: var(--success);
		white-space: nowrap;
	}
	.wh {
		margin-left: auto;
		padding-left: var(--space-2);
		font: var(--t-tiny);
		color: var(--text-2);
		white-space: nowrap;
	}
	.entry[data-side='ours'] > .col > .eh .wh {
		margin-left: 0;
	}
	/* The words: one card shape for all. Theirs on a plain surface, ours in a faint green (like
	   WhatsApp; the side carries it, the colour only helps), notes and remarks outlined. */
	.card {
		display: grid;
		justify-items: start;
		gap: var(--space-1);
		justify-self: start;
		max-width: calc(100% - 32px);
		min-width: 0;
		margin-left: 32px;
		padding: var(--space-2) var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		color: var(--text);
		font: var(--t-label);
		font-weight: 400;
		overflow-wrap: anywhere;
	}
	.entry[data-side='theirs'] > .col > .card {
		border-color: transparent;
		border-top-left-radius: var(--space-1);
		background: var(--surface-2);
	}
	.entry[data-side='ours'] > .col > .card {
		justify-self: end;
		margin-left: 0;
		border-color: transparent;
		border-top-right-radius: var(--space-1);
		background: color-mix(in srgb, var(--success) 16%, var(--surface-1));
	}
	.sub {
		color: var(--text-strong);
		font-weight: 600;
	}
	.text {
		min-width: 0;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	/* The entry's own buttons, under its words, on its side. */
	.acts {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin-left: 32px;
		min-width: 0;
		font: var(--t-label);
		font-weight: 400;
	}
	.entry[data-side='ours'] > .col > .acts {
		justify-content: flex-end;
		margin-left: 0;
	}
	.acts .btn.text.small {
		padding-inline: 0;
	}
	.edit {
		display: grid;
		gap: var(--space-2);
		margin-left: 32px;
	}
	.edit .acts {
		margin-left: 0;
	}
	/* Your entries' "…" is quiet until the row is pointed at or focused. */
	.entry .more {
		opacity: 0.55;
	}
	.entry:hover .more,
	.entry:focus-within .more,
	.more[aria-expanded='true'] {
		opacity: 1;
	}
	.more {
		width: 24px;
		height: 24px;
		min-height: 24px;
		margin: -3px 0 -3px calc(-1 * var(--space-1));
	}
	.sr {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
	}
	/* A long WhatsApp run, folded: one entry, its messages on a thread line under its icon. */
	.run-items {
		list-style: none;
		display: grid;
		gap: var(--space-3);
		margin: var(--space-1) 0 0 11px;
		padding: 0 0 0 20px;
		border-left: 1px solid var(--border);
	}
	.clamp {
		display: -webkit-box !important;
		-webkit-line-clamp: 3;
		line-clamp: 3;
		-webkit-box-orient: vertical;
		overflow: hidden;
	}
	.pic {
		display: block;
		max-width: 12rem;
		max-height: 10rem;
		border-radius: var(--radius-s);
	}
	.file {
		color: var(--text-strong);
	}
	.play {
		gap: var(--space-1);
	}
	audio {
		height: 32px;
		max-width: 100%;
	}
	.ask span {
		color: var(--text-strong);
	}
	.older {
		justify-self: start;
		margin-top: var(--space-2);
	}
	@media (max-width: 767px) {
		/* The tab already says Activity: the heading stays for screen readers only. */
		h2 {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip-path: inset(50%);
		}
		.show {
			margin-left: 0;
			width: 100%;
		}
		.show :global(.ui-field) {
			flex: 1;
			width: auto;
		}
		.entry:is([data-side='ours'], [data-side='theirs']) > .col {
			max-width: 90%;
		}
		.more {
			width: 36px;
			height: 36px;
		}
	}
</style>
