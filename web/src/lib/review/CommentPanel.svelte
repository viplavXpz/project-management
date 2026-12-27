<!--
	The comments of the room, beside the picture (under it on a phone).
	- Client: "Not sent yet (3)", on a second review "What you asked for: 7 of 8 made" with the answers,
	  then what was sent.
	- Studio: what the client said and is not recorded yet, then the comments and the team's own notes.
	Up to nine comments are one flat list. From ten (S7, S8) the shown item's come first and the other
	items fold with their counts, All / Open / Mine appear, the studio gets the filters the feedback board
	had (round, status, person, item) and tick boxes to give several to someone at once.
	Keys: J and K move between comments, Enter shows the selected one on the picture.
-->
<script lang="ts">
	import { tick, untrack, type Snippet } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import type { Fps } from '$lib/media/frames';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import AssigneePicker from './AssigneePicker.svelte';
	import BoardThumb from './BoardThumb.svelte';
	import CommentCard from './CommentCard.svelte';
	import VerdictButtons from './VerdictButtons.svelte';
	import { filterBoard, selectableIds, toggleAll, toggleOne, type BoardFilters } from './board';
	import { madeLine, notMadeText, type Change } from './room-rules';
	import { studioStatusText } from './vocabulary';
	import type { CommentStore } from './store.svelte';
	import { isStudioComment, isUnsent, type Comment, type CommentStudio } from './types';

	const MANY = 10;

	let {
		store,
		side,
		items,
		shownItem,
		numbers,
		changes = [],
		mayAnswer = false,
		rows,
		rounds = [],
		people = null,
		me = '',
		mayAssign = false,
		choosing = $bindable(false),
		head,
		hint = '',
		onopen,
		onnotyet,
		onfine,
		onchangeanswer,
		allGoodFor,
		onallgood,
		onanswered,
		onlog,
		onnote
	}: {
		store: CommentStore;
		side: 'client' | 'studio';
		/** The version's items in order: the version item id, its name and the file's fps. */
		items: { id: string; name: string; fps: Fps | null }[];
		shownItem: string | null;
		numbers: Map<string, number>;
		/** Client: what was asked for earlier, to check on this version. */
		changes?: Change[];
		mayAnswer?: boolean;
		/** Studio: the whole project's comments instead of this version's. */
		rows?: CommentStudio[];
		rounds?: { id: string; number: number; milestone_name: string; extra_status?: string | null }[];
		people?: { user_id: string; name: string }[] | null;
		me?: string;
		mayAssign?: boolean;
		/** Tick boxes are shown. */
		choosing?: boolean;
		/** What stands above the list: a request to answer, "General comment". */
		head?: Snippet;
		/** The line over the comments until the first exists (the client's how-to; empty for none). */
		hint?: string;
		/** Show a comment: its item, then its frame. */
		onopen: (c: Comment) => void;
		onnotyet?: (id: string) => void;
		onfine?: (id: string, on: boolean) => void;
		/** Looks good after Not yet. Answers why not, or ''. */
		onchangeanswer?: (c: Change) => Promise<string>;
		allGoodFor?: (item: string) => string[];
		onallgood?: (ids: string[]) => Promise<void>;
		onanswered?: () => void;
		onlog?: (commentId: string) => void;
		onnote?: (commentId: string) => void;
	} = $props();

	const m = useMutator();
	let filter = $state<'all' | 'open' | 'mine'>('all');
	let more = $state<BoardFilters>({ round: '', status: '', assignee: '', item: '', mine: false });
	let moreOpen = $state(false);
	let picked = $state(new Set<string>());
	let message = $state('');
	let list: HTMLDivElement | undefined = $state();

	const OPEN = new Set(['with_studio', 'being_changed', 'reopened', 'draft', 'logged', 'open', 'in_progress']);
	const all = $derived((rows ?? store.comments) as Comment[]);
	const many = $derived(all.length >= MANY);
	const filtering = $derived(many || rows !== undefined);

	const visible = $derived.by(() => {
		if (!filtering) return all;
		const simple = all.filter((c) =>
			filter === 'all' ? true : filter === 'open' ? OPEN.has(c.status) : c.mine || (isStudioComment(c) && !!me && c.assignee?.user_id === me)
		);
		return side === 'studio' ? (filterBoard(simple as CommentStudio[], more, me) as Comment[]) : simple;
	});

	/** The item a comment is shown under: a change an earlier version made is shown on the slot it has here. */
	function itemOf(c: Comment) {
		return items.find((i) => i.id === c.item_id) ?? items.find((i) => i.name === c.slot_name);
	}
	const fpsOf = (c: Comment): Fps | null => c.anchor.fps ?? itemOf(c)?.fps ?? null;

	interface Group {
		key: string;
		name: string;
		open: boolean;
		rows: Comment[];
	}
	const byNumber = (a: Comment, b: Comment) =>
		(numbers.get(a.id) ?? 1e9) - (numbers.get(b.id) ?? 1e9) || a.created_at.localeCompare(b.created_at);

	/** One flat list while there are few; by item from ten; by version for the whole project. */
	function groups(of: Comment[]): Group[] {
		if (rows) {
			const out = new Map<string, Group>();
			for (const c of of as CommentStudio[]) {
				const name = c.version_client_number ? `Version ${c.version_client_number}` : `Draft ${c.version_number}`;
				const milestone = rounds.find((r) => r.id === c.round_id)?.milestone_name;
				const g = out.get(c.version_id) ?? { key: c.version_id, name: milestone ? `${milestone}, ${name}` : name, open: true, rows: [] };
				g.rows.push(c);
				out.set(c.version_id, g);
			}
			return [...out.values()];
		}
		const sorted = [...of].sort(byNumber);
		if (of.length < MANY || items.length < 2) return [{ key: 'all', name: '', open: true, rows: sorted }];
		const order = [...items].sort((a, b) => Number(b.id === shownItem) - Number(a.id === shownItem));
		const out = order.map<Group>((i) => ({ key: i.id, name: i.name, open: i.id === shownItem, rows: sorted.filter((c) => itemOf(c)?.id === i.id) }));
		const rest = sorted.filter((c) => !itemOf(c));
		if (rest.length) out.push({ key: 'rest', name: 'Earlier versions', open: false, rows: rest });
		return out.filter((g) => g.rows.length > 0);
	}

	const changeOf = $derived(new Map(changes.map((c) => [c.id, c])));
	const unsent = $derived(visible.filter(isUnsent));
	const asked = $derived(visible.filter((c) => !isUnsent(c) && changeOf.has(c.id)));
	const sent = $derived(visible.filter((c) => !isUnsent(c) && !changeOf.has(c.id)));
	/** Changes not made yet or declined: their words come from the version they were asked on. */
	const notMade = $derived(changes.filter((c) => !c.made));
	const notSent = $derived(unsent.length > 0 && unsent.every((c) => !isStudioComment(c) && c.not_sent));
	const flat = $derived([...groups(unsent), ...groups(asked), ...groups(sent)].flatMap((g) => g.rows));

	const conflicted = $derived(new Set(store.conflicts.flatMap((f) => [f.a, f.b])));
	const disputes = $derived(new Map(store.disputes.map((d) => [d.comment_id, d])));
	function disputedBy(c: Comment): string[] {
		if (isStudioComment(c)) return c.disputed_by;
		const d = disputes.get(c.id);
		return d ? d.by : [];
	}

	// --- Moving through the list -------------------------------------------------------------

	function select(id: string) {
		store.select(id);
		const c = flat.find((x) => x.id === id);
		if (c) onopen(c);
	}

	function onkeydown(e: KeyboardEvent) {
		const t = e.target as HTMLElement;
		// The player has its own K; a dialog or the comment box keeps its keys.
		if (t.closest?.('textarea, input, select, [data-testid="video-player"], [role="dialog"], [role="menu"]')) return;
		if (e.ctrlKey || e.metaKey || e.altKey || document.querySelector('.ui-dialog')) return;
		const key = e.key.toLowerCase();
		if ((key !== 'j' && key !== 'k') || flat.length === 0) return;
		e.preventDefault();
		const at = flat.findIndex((c) => c.id === store.selected);
		const next = at < 0 ? 0 : Math.min(flat.length - 1, Math.max(0, at + (key === 'j' ? 1 : -1)));
		const c = flat[next];
		store.select(c.id);
		onopen(c);
		list?.querySelector<HTMLElement>(`[data-comment="${c.id}"] .open`)?.focus();
	}

	// A comment chosen on the picture comes into view here; the page itself never moves.
	$effect(() => {
		const id = store.selected;
		if (!id) return;
		untrack(() => {
			void tick().then(() => {
				const card = list?.querySelector<HTMLElement>(`[data-comment="${id}"]`);
				card?.closest('details')?.setAttribute('open', '');
				const box = card?.closest<HTMLElement>('[data-comments-scroll]');
				if (!card || !box) return;
				const c = card.getBoundingClientRect();
				const b = box.getBoundingClientRect();
				if (c.top < b.top) box.scrollTop -= b.top - c.top;
				else if (c.bottom > b.bottom) box.scrollTop += Math.min(c.bottom - b.bottom, c.top - b.top);
			});
		});
	});

	// --- Giving several at once ---------------------------------------------------------------

	const selectable = $derived(new Set(mayAssign ? selectableIds(visible.filter(isStudioComment), rounds as never) : []));
	const chosen = $derived([...picked].filter((id) => selectable.has(id)));
	const showTicks = $derived(side === 'studio' && mayAssign && (choosing || rows !== undefined) && selectable.size > 0);

	async function give(userId: string | null) {
		if (chosen.length === 0 || m.busy) return;
		message = '';
		const ids = [...chosen];
		const project = encodeURIComponent(store.project);
		const who = userId === me ? 'you' : (people?.find((p) => p.user_id === userId)?.name ?? 'them');
		// Taking back has no call for several: one after the other, as the board did.
		const result = await m.run(
			async () => {
				// Ticked by hand: a disputed one that was ticked is meant.
				if (userId) return sendJson(fetch, 'POST', `/api/projects/${project}/comments/assign`, { comment_ids: ids, user_id: userId, skip_disputed: false });
				let last!: Response;
				for (const id of ids) {
					last = await sendJson(fetch, 'PUT', `/api/projects/${project}/comments/${encodeURIComponent(id)}/assignee`, { user_id: null });
					if (!last.ok) break;
				}
				return last;
			},
			{ invalidate: false, done: `${ids.length} ${ids.length === 1 ? 'comment' : 'comments'} ${userId ? `given to ${who}` : 'taken back'}` }
		);
		if (result.status === 'error') message = messageOf(result);
		else if (result.status === 'ok') {
			picked = new Set();
			choosing = false;
		}
		onanswered?.();
	}

	const itemNames = $derived([...new Map((all as CommentStudio[]).map((c) => [c.item_id, c.slot_name])).entries()]);
	const STATUSES = ['open', 'in_progress', 'addressed', 'reopened', 'verified', 'not_changing', 'resolved'] as const;
	const active = $derived([more.round, more.status, more.assignee, more.item].filter(Boolean).length);
</script>

{#snippet card(c: Comment)}
	{@const ch = changeOf.get(c.id)}
	{@const studio = isStudioComment(c)}
	{@const draft = isUnsent(c) && !(!studio && c.not_sent)}
	<CommentCard
		comment={c}
		{side}
		number={numbers.get(c.id) ?? null}
		fps={fpsOf(c)}
		selected={store.selected === c.id}
		conflicted={conflicted.has(c.id)}
		disputedBy={disputedBy(c)}
		iDisagree={!!disputes.get(c.id)?.mine}
		mayHoldBack={store.mayHoldBack && draft && !studio}
		mayDelete={studio ? c.status === 'logged' && store.mayLog : c.status === 'draft' && c.mine}
		mayEdit={draft && (studio ? c.status === 'logged' && store.mayLog : c.mine)}
		mayDisagree={!studio && !c.mine && !c.logged && store.composer.allowed && !c.not_sent && (draft || c.status === 'with_studio' || c.status === 'being_changed')}
		busy={m.busy}
		tick={showTicks ? (selectable.has(c.id) ? picked.has(c.id) : null) : null}
		ontick={() => (picked = toggleOne(picked, c.id))}
		onselect={select}
		onhold={(held) => store.holdBack(m, c, held)}
		ondelete={() => store.remove(m, c)}
		onedit={async (body) => {
			const r = await store.edit(m, c, { body });
			message = r.status === 'error' ? messageOf(r) : '';
			return r.status === 'ok';
		}}
		ondisagree={(on) => store.disagree(m, c, on)}
		onlog={studio && onlog && c.side === 'client' && c.status === 'addressed' && c.addressed_in === store.version ? onlog : undefined}
		onnote={studio && !rows && onnote && c.side === 'client' && !isUnsent(c) ? onnote : undefined}
		thumb={rows && studio ? thumb : undefined}
		extra={ch && !ch.back && mayAnswer && onnotyet && onfine ? answer : undefined}
	/>
	{#snippet answer()}
		<VerdictButtons projectId={store.project} change={ch!} onnotyet={onnotyet!} onfine={onfine!} {onchangeanswer} {onanswered} />
	{/snippet}
	{#snippet thumb()}
		<BoardThumb projectId={store.project} commentId={c.id} hasSnapshot={(c as CommentStudio).has_snapshot} alt="{c.anchor.frame != null ? `Frame ${c.anchor.frame + 1} of ` : 'View of '}{c.slot_name}" />
	{/snippet}
{/snippet}

{#snippet rowsOf(of: Comment[])}
	{#each groups(of) as g (g.key)}
		{#if g.name}
			<details open={g.open}>
				<summary>{g.name} <span class="num">({g.rows.length})</span></summary>
				<ul>{#each g.rows as c (c.id)}<li>{@render card(c)}</li>{/each}</ul>
			</details>
		{:else}
			<ul>{#each g.rows as c (c.id)}<li>{@render card(c)}</li>{/each}</ul>
		{/if}
	{/each}
{/snippet}

<svelte:window {onkeydown} />

<div class="panel" bind:this={list} data-testid="comment-panel">
	{#if store.failed}
		<p class="line" role="status" data-testid="comments-failed">No connection. What you see may be out of date; trying again.</p>
	{/if}
	{@render head?.()}
	{#if hint}<p class="hint" data-testid={all.length === 0 ? 'comment-hint' : 'comment-hint-more'}>{hint}</p>{/if}

	{#if filtering && all.length > 0}
		<div class="filters" role="group" aria-label="Show">
			{#each [['all', 'All'], ['open', 'Open'], ['mine', 'Mine']] as [key, word] (key)}
				<button type="button" class="chip" aria-pressed={filter === key} onclick={() => (filter = key as typeof filter)}>{word}</button>
			{/each}
			{#if side === 'studio'}
				<button type="button" class="chip" aria-expanded={moreOpen} onclick={() => (moreOpen = !moreOpen)} data-testid="more-filters">
					Filter{active ? ` (${active})` : ''}
				</button>
			{/if}
		</div>
		{#if moreOpen && side === 'studio'}
			<div class="more" role="group" aria-label="Filter the comments">
				{#if rounds.length}
					<label><span>Round</span>
						<Select bind:value={more.round} label="Round" options={[{ value: '', label: 'All rounds' }, ...rounds.map((r) => ({ value: r.id, label: `Round ${r.number}, ${r.milestone_name}` }))]} />
					</label>
				{/if}
				<label><span>Status</span>
					<Select bind:value={more.status} label="Status" options={[{ value: '', label: 'Any status' }, ...STATUSES.map((s) => ({ value: s, label: studioStatusText(s) }))]} />
				</label>
				<label><span>Person</span>
					<Select bind:value={more.assignee} label="Person" options={[{ value: '', label: 'Anyone' }, { value: 'none', label: 'Nobody yet' }, ...(people ?? []).map((p) => ({ value: p.user_id, label: p.name }))]} />
				</label>
				<label><span>Item</span>
					<Select bind:value={more.item} label="Item" options={[{ value: '', label: 'All items' }, ...itemNames.map(([id, name]) => ({ value: id, label: name }))]} />
				</label>
			</div>
		{/if}
		{#if showTicks}
			<div class="bulk" role="group" aria-label="Give the selected comments" data-testid="bulk-bar">
				<label class="all">
					<input
						type="checkbox"
						aria-label="Select every comment that can be given out"
						checked={chosen.length > 0 && chosen.length === selectable.size}
						onchange={() => (picked = toggleAll(picked, [...selectable]))}
					/>
					<span>{chosen.length} selected</span>
				</label>
				{#if chosen.length > 0}
					{#if people?.length}<div class="who"><AssigneePicker {people} current="" label="Give {chosen.length} to" id="bulk-assign" onpick={give} /></div>{/if}
					<button type="button" class="btn quiet" aria-disabled={m.busy ? 'true' : undefined} onclick={() => give(me)}>Give them to me</button>
				{/if}
			</div>
		{/if}
		{#if visible.length === 0}
			<p class="line" data-testid="panel-empty">
				No comments match.
				<button type="button" class="btn quiet small" onclick={() => ((filter = 'all'), (more = { round: '', status: '', assignee: '', item: '', mine: false }))}>Clear</button>
			</p>
		{:else if active || filter !== 'all'}
			<p class="line" role="status">{visible.length} of {all.length}</p>
		{/if}
	{/if}
	<FormMessage {message} />

	{#if side === 'client' && unsent.length > 0}
		<section aria-labelledby="drafts-title" data-testid="drafts-section">
			<h2 id="drafts-title">{notSent ? 'Not sent' : 'Not sent yet'} ({unsent.length})</h2>
			{@render rowsOf(unsent)}
		</section>
	{/if}

	{#if side === 'studio' && unsent.length > 0}
		<section aria-labelledby="logged-title" data-testid="logged-section">
			<h2 id="logged-title">From the client, not recorded yet ({unsent.length})</h2>
			{@render rowsOf(unsent)}
		</section>
	{/if}

	{#if changes.length > 0}
		<section aria-labelledby="changes-title" data-testid="changes-section">
			<h2 id="changes-title">{madeLine(changes)}</h2>
			{#each items as i (i.id)}
				{@const ids = allGoodFor?.(i.name) ?? []}
				{#if ids.length > 0}
					<p class="line"><button type="button" class="btn text" onclick={() => onallgood?.(ids)} data-testid="all-good">All {ids.length} on {i.name} look good</button></p>
				{/if}
			{/each}
			{@render rowsOf(asked)}
			{#if notMade.length > 0}
				<ul>
					{#each notMade as ch (ch.id)}
						<li class="open-change" data-testid="not-made">
							<span class="num" aria-hidden="true">{ch.number ?? ''}</span>
							<div>
								<p class="strong">{ch.body}</p>
								<p class="warn">{ch.item}. {notMadeText(ch)}</p>
								{#if mayAnswer && onnotyet && onfine}
									<VerdictButtons projectId={store.project} change={ch} {onnotyet} {onfine} {onchangeanswer} {onanswered} />
								{/if}
							</div>
						</li>
					{/each}
				</ul>
			{/if}
		</section>
	{/if}

	{#if sent.length > 0}
		<section aria-labelledby="sent-title" data-testid="sent-section">
			<h2 id="sent-title">{side === 'client' ? 'Sent to the studio' : 'Comments'} ({sent.length})</h2>
			{@render rowsOf(sent)}
		</section>
	{/if}

	{#if all.length === 0 && changes.length === 0}
		<!-- The panel's own inset, as the hint and rows above have (round 3, 15). -->
		<div class="empty-inset"><EmptyState testid="no-comments" line={rows ? 'No feedback has been sent yet.' : 'No comments yet.'} /></div>
	{/if}
</div>

<style>
	.empty-inset {
		padding-inline: var(--space-4);
	}
	.hint {
		margin: 0;
		padding: var(--space-3) var(--space-4);
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
		border-bottom: 1px solid var(--border);
	}
	.panel {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		align-content: start;
	}
	h2,
	summary {
		margin: 0;
		padding: var(--space-3) var(--space-4) var(--space-2);
		font: var(--t-label);
		color: var(--text-2);
		border-bottom: 1px solid var(--border);
	}
	summary {
		display: list-item;
		min-height: var(--hit);
		list-style-position: inside;
		color: var(--text-strong);
		cursor: pointer;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	section + section {
		margin-top: var(--space-3);
	}
	.line {
		margin: 0;
		padding: var(--space-3) var(--space-4);
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.filters,
	.bulk {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-2);
		padding: var(--space-2) var(--space-4);
		border-bottom: 1px solid var(--border);
	}
	.chip {
		min-height: var(--hit);
		min-width: var(--hit);
		padding: 0 var(--space-3);
		background: none;
		border: 1px solid transparent;
		border-radius: var(--radius-input);
		font: var(--t-label);
		color: var(--text-2);
		cursor: pointer;
	}
	.chip[aria-pressed='true'],
	.chip[aria-expanded='true'] {
		color: var(--text-strong);
		border-color: var(--control-line);
	}
	.more {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: var(--space-2);
		padding: var(--space-3) var(--space-4);
		border-bottom: 1px solid var(--border);
	}
	.more label {
		min-width: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	.all {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--hit);
		font: var(--t-label);
	}
	.who {
		flex: 1 1 10rem;
	}
	.open-change {
		display: grid;
		grid-template-columns: 26px minmax(0, 1fr);
		gap: var(--space-3);
		padding: var(--space-3) var(--space-4);
		border-bottom: 1px solid var(--border);
	}
	.open-change > .num {
		display: grid;
		place-items: center;
		width: 26px;
		height: 26px;
		border: 1px solid var(--control-line);
		border-radius: 50%;
		font: var(--t-tiny);
		color: var(--text-strong);
	}
	.open-change p {
		margin: 0 0 var(--space-1);
		overflow-wrap: anywhere;
	}
	.strong {
		color: var(--text-strong);
	}
	.warn {
		font: var(--t-label);
		font-weight: 400;
		color: var(--warning);
	}
</style>
