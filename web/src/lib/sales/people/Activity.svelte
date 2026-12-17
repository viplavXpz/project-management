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
	 */
	import type { Snippet } from 'svelte';
	import { onMount, untrack } from 'svelte';
	import { page } from '$app/state';
	import { api, sendJson } from '$lib/api/client';
	import { currentZone, formatInstant, clockAt } from '$lib/format';
	import { onLive } from '$lib/live/connection.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { CALENDAR, HISTORY, MAIL, MESSAGE, MORE, PHONE, PLAY } from '$lib/ui/icons';
	import { createMutator } from '$lib/ui/mutate.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { personCalls, recordingUrl, type PersonCall } from '../calls/api';
	import type { EmailView } from '../google/types';
	import { refusalText, sendQueue } from '../whatsapp/composer';
	import { newestSeen } from '../whatsapp/window';
	import type { WaMessage, WaThread } from '../whatsapp/types';
	import {
		FILTERS,
		applyFilter,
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
		type ActivityIcon,
		type ActivityItem,
		type ComposeMode,
		type WaPhase
	} from './activity';
	import ActivityComposer from './ActivityComposer.svelte';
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
	const zone = $derived(currentZone());

	// ---- The history: the page's first page, then older pages on request.
	let older = $state<TimelineItem[]>([]);
	let before = $state<string | null>(null);
	let loadingOlder = $state(false);
	// A new lead starts from its first page; the same lead read again (a live hint, an edit, the
	// rep's own note) keeps the older pages shown (`keepOlder`).
	let olderOf = '';
	let firstShown: TimelineItem[] = [];
	$effect(() => {
		const page = timeline;
		const id = personId;
		untrack(() => {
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
	const retryWa = (m: WaMessage) => void (m.template ? postWa({ template: m.template }) : postWa({ text: m.body }));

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

	const ICON: Record<ActivityIcon, string> = {
		call: PHONE,
		whatsapp: MESSAGE,
		email: MAIL,
		note: 'M4 20h4L19 9l-4-4L4 16v4zM13.5 6.5l4 4',
		meeting: CALENDAR,
		change: HISTORY
	};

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
</script>

{#snippet row(i: ActivityItem)}
	{#if i.side}
		<!-- A message or an email: a bubble on its writer's side, theirs left, ours right. -->
		<li class="msg" data-side={i.side} data-kind={i.group} data-testid="activity-item">
			<div class="say">
				<span class="meta num" title={formatInstant(i.at)}>
					<span class="mi" aria-hidden="true"><Icon path={ICON[i.icon]} size={12} /></span>
					{#if i.group === 'whatsapp'}<span class="sr">{i.title}: </span>{/if}
					{[i.by, clockAt(i.at, zone), i.group === 'whatsapp' ? i.detail : ''].filter(Boolean).join(' · ')}
				</span>
				<div class="bubble" data-testid={i.wa ? 'wa-message' : 'email-message'}>
					{#if i.group === 'email'}
						<span class="head">{i.title}{#if i.detail}<span class="d">{` · ${i.detail}`}</span>{/if}</span>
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
						<span class="text" class:clamp={isLong(i) && !expanded.has(i.key)}>{i.body}</span>
					{/if}
					{#if isLong(i) || (i.threadId && email?.can_send && i.side === 'theirs')}
						<span class="row">
							{#if isLong(i)}
								<button type="button" class="btn text small" onclick={() => toggle(i.key)}>{expanded.has(i.key) ? 'Show less' : 'Show all'}</button>
							{/if}
							{#if i.threadId && email?.can_send && i.side === 'theirs'}
								<button type="button" class="btn text small" onclick={() => reply(i)} data-testid="email-reply">Reply</button>
							{/if}
						</span>
					{/if}
				</div>
				{#if i.wa?.status === 'failed'}
					<span class="problem" role="alert">
						{i.wa.error ?? 'WhatsApp did not accept the message.'}
						<button type="button" class="btn text small" onclick={() => i.wa && retryWa(i.wa)}>Retry</button>
					</span>
				{/if}
			</div>
		</li>
	{:else}
		{@const can = i.entry ? entryActions(i.entry) : null}
		{@const rec = i.callId ? recs.get(i.callId) : undefined}
		<li class="ev" data-kind={i.group} data-testid={i.entry ? 'timeline-entry' : 'activity-item'}>
			<span class="ic" aria-hidden="true"><Icon path={ICON[i.icon]} size={14} /></span>
			<span class="t">{i.title}{#if i.callId && i.title === 'Answered' && talkText(talk.get(i.callId))}<span class="d">{` · ${talkText(talk.get(i.callId))}`}</span>{/if}{#if i.detail}<span class="d">{` · ${i.detail}`}</span>{/if}{#if i.entry?.edited}<span class="d">{' (edited)'}</span>{/if}</span>
			<span class="when num" title={formatInstant(i.at)}>
				{clockAt(i.at, zone)}{#if i.who}{` · ${firstName(i.who)}`}{/if}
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
			</span>
			{#if i.entry && editing === i.entry.id}
				{@const e = i.entry}
				<span class="body edit">
					<textarea class="input" rows="2" maxlength="4000" bind:value={text} aria-label="Edit the note" data-testid="entry-edit-text"></textarea>
					<span class="row">
						<button type="button" class="btn quiet small" aria-disabled={mutator.busy ? 'true' : undefined} onclick={() => saveEdit(e)} data-testid="entry-edit-save">Save</button>
						<button type="button" class="btn text small" onclick={() => (editing = null)}>Cancel</button>
					</span>
				</span>
			{:else if i.body || rec === 'ready'}
				<span class="body">
					{#if i.body}
						<span class="text">{i.body}</span>
					{/if}
					{#if i.callId && rec === 'ready'}
						{#if playing?.id === i.callId}
							<!-- svelte-ignore a11y_media_has_caption -->
							<audio controls autoplay src={playing.url} data-testid="call-recording"></audio>
						{:else}
							<button type="button" class="btn text small play" onclick={() => i.callId && play(i.callId)} data-testid="call-play"
								><Icon path={PLAY} size={14} />Play</button
							>
						{/if}
					{/if}
				</span>
			{/if}
			{#if i.entry && open === i.entry.id && can}
				{@const e = i.entry}
				<span class="actions" role="group" aria-label="This entry">
					{#if can.editText}<button type="button" class="btn quiet small" onclick={() => startEdit(e)} data-testid="entry-edit">{e.kind === 'note' ? 'Edit' : 'Edit note'}</button>{/if}
					{#if can.change}<button type="button" class="btn quiet small" onclick={() => { open = null; onchange(e); }} data-testid="entry-change">Change</button>{/if}
					{#if can.delete}<button type="button" class="btn quiet small danger" onclick={() => { open = null; asking = e.id; }} data-testid="entry-delete">Delete</button>{/if}
				</span>
			{/if}
			{#if i.entry && asking === i.entry.id}
				{@const e = i.entry}
				<span class="actions ask" role="alertdialog" aria-label={deleteQuestion(e)}>
					<span>{deleteQuestion(e)}</span>
					<button type="button" class="btn small danger" aria-disabled={mutator.busy ? 'true' : undefined} onclick={() => remove(e)} data-testid="entry-delete-yes">Delete</button>
					<button type="button" class="btn quiet small" onclick={() => (asking = null)}>Cancel</button>
				</span>
			{/if}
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
		<div class="filters" role="group" aria-label="Show">
			{#each FILTERS as f (f.value)}
				<button type="button" class="chip" aria-pressed={filter === f.value} onclick={() => (filter = f.value)} data-testid="activity-filter-{f.value}">
					{f.label}{#if f.value !== 'all' && counts[f.value] > 0}<span class="c num">{counts[f.value]}</span>{/if}
				</button>
			{/each}
		</div>
	</div>
	<ActivityComposer
		personId={person.id}
		bind:mode
		bind:threadId
		{wa}
		{waPhase}
		{waSending}
		{waSendingTemplate}
		{waProblem}
		{waOff}
		onwasend={(t) => postWa({ text: t })}
		onwatemplate={(name) => void postWa({ template: name })}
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

	{#if days.length === 0}
		<EmptyState
			testid="timeline-empty"
			line={filter === 'all' ? 'Nothing yet. Add a note after your next call.' : `No ${FILTERS.find((f) => f.value === filter)?.label.toLowerCase()} yet.`}
			action={filter === 'all' ? undefined : { label: 'Show all', onclick: () => (filter = 'all') }}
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
						<li class="run" data-testid="activity-run">
							<p class="run-head" id="{runId(r.key)}-h">
								<span class="mi" aria-hidden="true"><Icon path={MESSAGE} size={12} /></span>WhatsApp · {r.items.length} messages
							</p>
							<ol class="run-items" id={runId(r.key)} aria-labelledby="{runId(r.key)}-h">
								{#each runShown(r, openRuns) as i (i.key)}
									{@render row(i)}
								{/each}
							</ol>
							{#if r.items.length > RUN_SHOW}
								<button
									type="button"
									class="btn text small run-toggle"
									aria-expanded={isOpen}
									aria-controls={runId(r.key)}
									onclick={() => toggleRun(r.key)}
									data-testid="activity-run-toggle">{isOpen ? 'Show fewer' : `Show all ${r.items.length} messages`}</button
								>
							{/if}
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
		min-height: var(--hit-s);
	}
	h2 {
		margin: 0;
		font: var(--t-strong);
		white-space: nowrap;
	}
	.filters {
		display: flex;
		flex-wrap: wrap;
		justify-content: flex-end;
		gap: 5px;
		margin-left: auto;
	}
	.chip {
		display: inline-flex;
		align-items: center;
		gap: 5px;
		min-height: 26px;
		padding: 0 9px;
		border: 1px solid var(--border);
		border-radius: var(--radius-round);
		background: transparent;
		color: var(--text);
		font: var(--t-tiny);
		white-space: nowrap;
		cursor: pointer;
	}
	.chip:hover {
		border-color: var(--control-line);
		color: var(--text-strong);
	}
	.chip[aria-pressed='true'] {
		background: var(--text-strong);
		border-color: var(--text-strong);
		color: var(--bg);
	}
	.chip .c {
		color: var(--text-2);
	}
	.chip[aria-pressed='true'] .c {
		color: var(--bg);
	}
	.feed {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.day {
		padding: var(--space-3) 0 var(--space-1);
		font: var(--t-tiny);
		color: var(--text-2);
	}
	.ev {
		display: grid;
		grid-template-columns: 24px minmax(0, 1fr) auto;
		gap: 2px var(--space-2);
		align-items: start;
		padding: 7px 0 8px;
		border-bottom: 1px solid var(--border);
	}
	.ic {
		width: 24px;
		height: 24px;
		border-radius: 50%;
		background: var(--surface-2);
		color: var(--text-2);
		display: flex;
		align-items: center;
		justify-content: center;
	}
	.t {
		min-width: 0;
		padding-top: 2px;
		color: var(--text-strong);
		font: var(--t-label);
		font-weight: 600;
		overflow-wrap: anywhere;
	}
	.t .d {
		font-weight: 400;
		color: var(--text);
	}
	.when {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		padding-top: 3px;
		font: var(--t-tiny);
		color: var(--text-2);
		white-space: nowrap;
	}
	/* Your entries' "…" is quiet until the row is pointed at or focused. */
	.ev .more {
		opacity: 0.55;
	}
	.ev:hover .more,
	.ev:focus-within .more,
	.more[aria-expanded='true'] {
		opacity: 1;
	}
	.more {
		width: 24px;
		height: 24px;
		min-height: 24px;
		margin: -3px 0;
	}
	.body {
		grid-column: 2 / 4;
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-2);
		min-width: 0;
		color: var(--text);
		font: var(--t-label);
		font-weight: 400;
	}
	.body.edit {
		display: grid;
	}
	.text {
		min-width: 0;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	/* Messages and emails (owner, 17 Dec): bubbles, theirs on the left on a plain surface, ours on
	   the right in a faint green, like WhatsApp. The side carries it; the colour only helps. */
	.msg {
		display: flex;
		padding: 5px 0;
	}
	.msg[data-side='ours'] {
		justify-content: flex-end;
	}
	.say {
		display: grid;
		justify-items: start;
		gap: 2px;
		max-width: 80%;
		min-width: 0;
	}
	.msg[data-side='ours'] .say {
		justify-items: end;
	}
	.meta {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		font: var(--t-tiny);
		color: var(--text-2);
	}
	.mi {
		display: inline-flex;
	}
	.bubble {
		display: grid;
		justify-items: start;
		gap: var(--space-1);
		max-width: 100%;
		min-width: 0;
		padding: 6px 10px;
		border-radius: var(--radius-card);
		border-top-left-radius: var(--space-1);
		background: var(--surface-2);
		color: var(--text);
		font: var(--t-label);
		font-weight: 400;
		overflow-wrap: anywhere;
	}
	.msg[data-side='ours'] .bubble {
		border-top-left-radius: var(--radius-card);
		border-top-right-radius: var(--space-1);
		background: color-mix(in srgb, var(--success) 16%, var(--surface-1));
	}
	.bubble .head {
		color: var(--text-strong);
		font-weight: 600;
	}
	.bubble .head .d {
		font-weight: 400;
		color: var(--text);
	}
	.say .problem {
		font: var(--t-tiny);
	}
	.sr {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
	}
	/* A long WhatsApp run, folded: one block, the last three shown. */
	.run {
		padding: var(--space-1) 0 var(--space-2);
		border-bottom: 1px solid var(--border);
	}
	.run-head {
		display: flex;
		align-items: center;
		gap: var(--space-1);
		margin: 0;
		padding-top: var(--space-1);
		font: var(--t-tiny);
		color: var(--text-2);
	}
	.run-items {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.run-toggle {
		margin-top: var(--space-1);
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
	.problem {
		color: var(--danger);
	}
	.row,
	.actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.actions {
		grid-column: 2 / 4;
		padding-top: var(--space-1);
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
		.head {
			flex-wrap: wrap;
		}
		.filters {
			margin-left: 0;
			justify-content: flex-start;
		}
		.chip {
			min-height: 36px;
			padding: 0 12px;
			font: var(--t-label);
		}
		.more {
			width: 36px;
			height: 36px;
		}
	}
</style>
