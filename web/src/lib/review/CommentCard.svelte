<!--
	One comment of the room: its number, who wrote it, the words, where it points, and its state in the
	reader's words. One's own unsent comment is edited by clicking its words; the rest is in "...".
	Long text folds after five lines. The studio's part (who has it, Not started / In progress / Done) is
	`StudioCardActions`; a client's answer to a change is `VerdictButtons`.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import type { Fps } from '$lib/media/frames';
	import { istToday } from '$lib/format';
	import OverflowMenu from '$lib/ui/OverflowMenu.svelte';
	import Status from '$lib/ui/Status.svelte';
	import type { StatusKind } from '$lib/ui/icons';
	import Tooltip from '$lib/ui/Tooltip.svelte';
	import type { MenuEntry } from '$lib/ui/types';
	import { MAX_BODY } from './composer-rules';
	import { addedByLine, cardHeading, nameList, whereText } from './room-rules';
	import { clientStatusText, loggedLine, studioStatusText } from './vocabulary';
	import { noteDetail } from './review-rules';
	import { authorName, isStudioComment, isUnsent, type Comment } from './types';
	import SnapshotThumb from './SnapshotThumb.svelte';
	import StudioCardActions from './StudioCardActions.svelte';

	let {
		comment,
		side,
		number = null,
		fps = null,
		selected = false,
		conflicted = false,
		disputedBy = [],
		iDisagree = false,
		mayHoldBack = false,
		mayDelete = false,
		mayEdit = false,
		mayDisagree = false,
		busy = false,
		extra,
		thumb,
		tick = null,
		ontick,
		onselect,
		onhold,
		ondelete,
		onedit,
		ondisagree,
		onlog,
		onnote
	}: {
		comment: Comment;
		side: 'client' | 'studio';
		/** The number shown (`shownNumbers`); null for an internal note. */
		number?: number | null;
		fps?: Fps | null;
		selected?: boolean;
		conflicted?: boolean;
		/** Colleagues who disagree (client), or who at the client disagrees (studio). */
		disputedBy?: string[];
		iDisagree?: boolean;
		mayHoldBack?: boolean;
		mayDelete?: boolean;
		mayEdit?: boolean;
		mayDisagree?: boolean;
		busy?: boolean;
		/** The answer buttons of a change. */
		extra?: Snippet;
		/** The frame it was written on (the project's whole list). */
		thumb?: Snippet;
		/** Choosing several: whether this one is ticked; null when it cannot be given out. */
		tick?: boolean | null;
		ontick?: () => void;
		onselect: (id: string) => void;
		onhold?: (held: boolean) => void;
		ondelete?: () => void;
		onedit?: (body: string) => Promise<boolean>;
		ondisagree?: (on: boolean) => void;
		/** Studio: the client said "not yet" about this change. */
		onlog?: (commentId: string) => void;
		/** Studio: an internal note at the same spot. */
		onnote?: (commentId: string) => void;
	} = $props();

	const c = $derived(comment);
	const unsent = $derived(isUnsent(c));
	const internal = $derived(isStudioComment(c) && c.side === 'studio');
	const mine = $derived(c.mine);
	const who = $derived(side === 'client' && mine ? 'You' : authorName(c));
	const what = $derived(number != null ? `comment ${number}` : 'note');
	const held = $derived(!isStudioComment(c) ? (c.held_back_by_name ?? null) : null);
	const status = $derived.by(() => {
		if (isStudioComment(c)) return internal ? (c.status === 'resolved' ? 'Team note, resolved' : 'Team note') : unsent ? '' : studioStatusText(c.status);
		if (c.not_sent) return 'Not sent';
		return unsent ? '' : clientStatusText(c.status, c.addressed_in_client_number, c.not_changing_reason);
	});
	/** The state as a small coloured chip: not started grey, being worked on blue, fixed green. */
	const chip = $derived.by<StatusKind>(() => {
		if (internal) return 'neutral';
		switch (c.status) {
			case 'in_progress':
			case 'with_studio':
			case 'being_changed':
				return 'in_progress';
			case 'addressed':
			case 'verified':
			case 'changed':
			case 'confirmed':
			case 'resolved':
				return 'done';
			case 'not_changing':
				return 'neutral';
			default:
				return 'not_started';
		}
	});
	const fixed = $derived(c.status === 'changed' || c.status === 'confirmed' || c.status === 'addressed' || c.status === 'verified');

	let editing = $state(false);
	let text = $state('');
	let open = $state(false);
	let clipped = $state(false);
	let area: HTMLTextAreaElement | undefined = $state();
	$effect(() => {
		area?.focus();
	});
	function edit() {
		text = c.body;
		editing = true;
	}
	async function saveEdit() {
		if (busy || !text.trim() || text.trim().length > MAX_BODY) return;
		if (text.trim() === c.body || (await onedit?.(text))) editing = false;
	}

	/** Whether the folded text hides something. */
	function fold(node: HTMLElement) {
		const read = () => {
			if (!open) clipped = node.scrollHeight > node.clientHeight + 2;
		};
		const ro = new ResizeObserver(read);
		ro.observe(node);
		read();
		return { destroy: () => ro.disconnect() };
	}

	const menu = $derived.by<MenuEntry[]>(() => {
		const out: MenuEntry[] = [];
		if (mayEdit) out.push({ label: 'Edit', onselect: edit });
		if (mayHoldBack) out.push({ label: held ? 'Send it after all' : "Don't send this one", onselect: () => onhold?.(!held) });
		if (onnote) out.push({ label: 'Add a team note here', onselect: () => onnote?.(c.id) });
		if (onlog) out.push({ label: 'The client says: not yet', onselect: () => onlog?.(c.id) });
		if (mayDelete) out.push({ label: 'Delete', danger: true, onselect: () => ondelete?.() });
		return out;
	});
</script>

<article
	class="comment"
	class:selected
	data-testid="comment-card"
	data-comment={c.id}
	data-status={c.status}
	aria-current={selected ? 'true' : undefined}
>
	{#if tick !== null}
		<label class="tick">
			<input type="checkbox" checked={tick} onchange={() => ontick?.()} aria-label="Select {what}" />
		</label>
	{/if}
	<span class="n num" class:note={number == null} data-testid="comment-tag" aria-hidden="true">{number ?? ''}</span>
	<div class="main">
		<button type="button" class="open" onclick={() => onselect(c.id)}>
			{#if number == null}<span class="sr-only">{what}, </span>{/if}<span class="who">{cardHeading(number, who)}</span><span class="sr-only">. Show on the picture</span>
		</button>
		{#if editing}
			<label class="sr-only" for="edit-{c.id}">Edit {what}</label>
			<textarea
				id="edit-{c.id}"
				class="input"
				rows="3"
				bind:this={area}
				bind:value={text}
				onkeydown={(e) => {
					if (e.key === 'Escape') {
						e.stopPropagation();
						editing = false;
					} else if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) void saveEdit();
				}}
			></textarea>
			<div class="row">
				<button type="button" class="btn quiet" aria-disabled={busy || !text.trim() ? 'true' : undefined} onclick={saveEdit}>Save</button>
				<button type="button" class="btn quiet small" onclick={() => (editing = false)}>Cancel</button>
			</div>
		{:else}
			{#if mayEdit}
				<Tooltip text="Click to edit">
					{#snippet children({ props })}
						<button {...props} type="button" class="body own" class:open-text={open} use:fold onclick={edit}>{c.body || 'No words yet. Say what is missing'}<span class="sr-only"> (edit)</span></button>
					{/snippet}
				</Tooltip>
			{:else}
				<p class="body" class:open-text={open} use:fold>{c.no_text ? 'no text' : c.body}</p>
			{/if}
			{#if clipped || open}
				<button type="button" class="more" onclick={() => (open = !open)}>{open ? 'Show less' : 'Show all'}</button>
			{/if}
		{/if}
		<p class="meta" data-testid="comment-where">{whereText(c, fps)}</p>
		{#if status}
			{@const said = `${status}${isStudioComment(c) && c.done && !fixed ? ', done' : ''}`}
			<!-- A short state is a chip; a long one (a reason) stays a line of words. -->
			<p class="meta" class:fixed data-testid="comment-status">{#if said.length <= 30}<Status kind={chip} text={said} />{:else}{said}{/if}</p>
		{/if}
		{#if isStudioComment(c) && c.not_changing_reason && c.status === 'not_changing'}<p class="meta">{c.not_changing_reason}</p>{/if}
		{#if held}<p class="meta" data-testid="held-back">Left out by {held}</p>{/if}
		{#if disputedBy.length > 0}
			<p class="meta flag" data-testid="disputed">
				{side === 'studio'
					? `The client team disagrees on this: ${nameList(disputedBy)}`
					: `${iDisagree && disputedBy.length === 1 ? 'You disagree' : `${nameList(disputedBy)} ${disputedBy.length === 1 ? 'disagrees' : 'disagree'}`}`}
			</p>
		{:else if conflicted}
			<p class="meta flag" data-testid="conflict-badge">Conflicts with another comment</p>
		{/if}
		{#if !isStudioComment(c) && c.logged}
			<p class="meta" data-testid="logged-line">{loggedLine(c.logged, istToday())}</p>
			{#if noteDetail(c.logged.note)}<p class="meta" data-testid="logged-note">{noteDetail(c.logged.note)}</p>{/if}
		{/if}
		{#if isStudioComment(c) && addedByLine(authorName(c), c.logged_by?.name)}<p class="meta">{addedByLine(authorName(c), c.logged_by?.name)}</p>{/if}
		{@render thumb?.()}
		{#if side === 'studio' && selected && c.number != null && !unsent && !thumb}<SnapshotThumb comment={c} />{/if}
		{#if mayDisagree}
			<button type="button" class="btn text disagree" aria-pressed={iDisagree} aria-disabled={busy ? 'true' : undefined} onclick={() => !busy && ondisagree?.(!iDisagree)}>
				{iDisagree ? 'Agree after all' : 'Disagree'}
			</button>
		{/if}
		{@render extra?.()}
		{#if isStudioComment(c)}<StudioCardActions comment={c} more={unsent ? [] : menu} />{/if}
	</div>
	{#if menu.length > 0 && !editing && (side === 'client' || unsent)}
		<div class="menu"><OverflowMenu label={mayEdit && mayDelete ? `Edit or delete ${what}` : `More for ${what}`} items={menu} /></div>
	{/if}
</article>

<style>
	.comment {
		display: grid;
		grid-template-columns: 24px minmax(0, 1fr) auto;
		column-gap: var(--space-3);
		padding: var(--space-3) var(--space-4) var(--space-3) calc(var(--space-4) - 2px);
		border-bottom: 1px solid var(--border);
		border-left: 2px solid transparent;
		isolation: isolate;
	}
	.comment:has(.tick) {
		grid-template-columns: var(--hit) 24px minmax(0, 1fr) auto;
		padding-left: 0;
		column-gap: var(--space-2);
	}
	.selected {
		background: var(--surface-1);
		border-left-color: var(--text-strong);
	}
	.tick {
		display: grid;
		place-items: center;
		width: var(--hit);
		height: var(--hit);
		margin-top: calc(-1 * var(--space-2));
	}
	.n {
		display: grid;
		place-items: center;
		width: 24px;
		height: 24px;
		border: 1px solid var(--control-line);
		border-radius: 50%;
		font: var(--t-tiny);
		color: var(--text-strong);
		overflow-wrap: normal;
	}
	.n.note {
		width: 10px;
		height: 10px;
		margin: 8px;
	}
	.selected .n:not(.note) {
		background: var(--text-strong);
		color: var(--bg);
	}
	.main {
		display: grid;
		gap: var(--space-1);
		min-width: 0;
	}
	/* The row's own button covers number, name and where; the controls lie above it. */
	.comment,
	.main {
		position: relative;
	}
	.open {
		justify-self: start;
		min-height: 24px;
		padding: 0;
		background: none;
		border: 0;
		text-align: left;
		cursor: pointer;
	}
	.main {
		position: static;
	}
	.open::before {
		content: '';
		position: absolute;
		inset: 0;
	}
	.open:focus-visible {
		outline: none;
	}
	.open:focus-visible::before {
		outline: 2px solid var(--focus);
		outline-offset: -2px;
	}
	.who {
		font: var(--t-label);
		color: var(--text-2);
	}
	.body {
		position: relative;
		margin: 0;
		padding: 0;
		background: none;
		border: 0;
		font: var(--t-body);
		color: var(--text-strong);
		text-align: left;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		hyphens: manual;
		display: -webkit-box;
		-webkit-line-clamp: 5;
		line-clamp: 5;
		-webkit-box-orient: vertical;
		overflow: hidden;
		pointer-events: none;
	}
	.body.own {
		/* 24 px tall without moving the words: the padding is taken back by the margin. */
		padding-block: 1px;
		margin-block: -1px;
		pointer-events: auto;
		cursor: text;
		justify-self: start;
		width: 100%;
	}
	.body.own:hover {
		text-decoration: underline dotted var(--control-line);
		text-underline-offset: 4px;
	}
	.open-text {
		display: block;
		overflow: visible;
	}
	.meta {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	.fixed {
		color: var(--success);
	}
	.flag {
		color: var(--warning);
	}
	.more,
	.disagree {
		justify-self: start;
	}
	.more {
		position: relative;
		min-height: var(--hit);
		padding: 0;
		background: none;
		border: 0;
		font: var(--t-label);
		color: var(--text-strong);
		text-decoration: underline;
		text-underline-offset: 4px;
		cursor: pointer;
	}
	.disagree {
		padding-left: 0;
		color: var(--text-2);
		font-weight: 400;
	}
	.row {
		display: flex;
		gap: var(--space-2);
	}
	.row,
	.disagree,
	.menu,
	.tick,
	textarea,
	.main > :global(div) {
		position: relative;
		z-index: 1;
	}
	.menu {
		margin: calc(-1 * var(--space-2)) calc(-1 * var(--space-3)) 0 0;
	}
	/* A finger: the buttons of a comment are 44 px high on a phone. */
	@media (max-width: 767px) {
		.comment :global(.btn.small),
		.comment :global(.btn.icon) {
			min-height: 44px;
		}
	}
</style>
