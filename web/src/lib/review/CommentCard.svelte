<!--
	One comment in the panel: number (or Draft / Logged), author, body, what is marked, the status
	in the audience's words, "Left out by Asha" with the hold-back toggle (client senders), a
	conflict badge, and the author's Delete. The `{#if side === 'studio'}` block is where Slice C
	(`<SnapshotThumb>`) and Slice E (`<StudioCardActions>`) each add one line.
-->
<script lang="ts">
	import type { Fps } from '$lib/media/frames';
	import { istToday } from '$lib/format';
	import { clientStatusText, loggedLine, markSummary, studioStatusText } from './vocabulary';
	import { noteDetail } from './review-rules';
	import { authorName, isStudioComment, isUnsent, type Comment } from './types';
	import SnapshotThumb from './SnapshotThumb.svelte';
	import StudioCardActions from './StudioCardActions.svelte';
	import VerdictButtons from './VerdictButtons.svelte';

	let {
		comment,
		side,
		fps = null,
		selected = false,
		conflicted = false,
		mayHoldBack = false,
		mayDelete = false,
		busy = false,
		projectId,
		onreopen,
		onlog,
		versionId,
		onchanged,
		onselect,
		onhold,
		ondelete
	}: {
		comment: Comment;
		side: 'client' | 'studio';
		fps?: Fps | null;
		selected?: boolean;
		conflicted?: boolean;
		mayHoldBack?: boolean;
		mayDelete?: boolean;
		busy?: boolean;
		/** With `onreopen`: the client's check of an addressed comment (D16). */
		projectId?: string;
		onreopen?: (commentId: string) => void;
		/** Studio, Log mode (gate P-1): log the client's "still needs work" on a change of `versionId`. */
		onlog?: (commentId: string) => void;
		versionId?: string;
		onchanged?: () => void;
		onselect: (id: string) => void;
		onhold?: (held: boolean) => void;
		ondelete?: () => void;
	} = $props();

	const c = $derived(comment);
	const unsent = $derived(isUnsent(c));
	const tag = $derived(c.number != null ? `#${c.number}` : unsent ? (side === 'studio' ? 'Logged' : 'Draft') : 'Studio note');
	const status = $derived(
		isStudioComment(c)
			? studioStatusText(c.status)
			: clientStatusText(c.status, c.addressed_in_client_number, c.not_changing_reason)
	);
	const mark = $derived(markSummary({ ...c.anchor, fps: c.anchor.fps ?? fps }));
	const held = $derived(!isStudioComment(c) ? (c.held_back_by_name ?? null) : null);
</script>

<article
	class="card-comment"
	class:selected
	class:unsent
	data-testid="comment-card"
	data-comment={c.id}
	data-status={c.status}
	aria-current={selected ? 'true' : undefined}
>
	<button type="button" class="open" onclick={() => onselect(c.id)}>
		<span class="tag" data-testid="comment-tag">{tag}</span>
		<span class="who">{authorName(c)}</span>
		<span class="mark muted">{mark}</span>
		<span class="sr-only">. Show on the picture</span>
	</button>
	<p class="body">{c.body}</p>
	<p class="status" data-testid="comment-status">
		<span class="dot" aria-hidden="true">●</span>
		{status}
		{#if conflicted}<span class="conflict" data-testid="conflict-badge">· Conflicts with another comment</span>{/if}
	</p>
	{#if !isStudioComment(c) && c.logged}
		<p class="muted small" data-testid="logged-line">{loggedLine(c.logged, istToday())}</p>
		{#if noteDetail(c.logged.note)}
			<p class="muted small" data-testid="logged-note">{noteDetail(c.logged.note)}</p>
		{/if}
	{/if}
	{#if held}
		<p class="muted small" data-testid="held-back">Left out by {held}</p>
	{/if}
	{#if (mayHoldBack && !isStudioComment(c) && c.status === 'draft') || (mayDelete && unsent)}
		<div class="actions">
			{#if mayHoldBack && !isStudioComment(c) && c.status === 'draft'}
				<button
					type="button"
					class="btn secondary small"
					aria-pressed={!!held}
					aria-disabled={busy ? 'true' : undefined}
					onclick={() => !busy && onhold?.(!held)}
				>
					{held ? 'Put back in the send' : 'Leave out of the send'}
				</button>
			{/if}
			{#if mayDelete && unsent}
				<button type="button" class="btn secondary small" aria-disabled={busy ? 'true' : undefined} onclick={() => !busy && ondelete?.()}>
					Delete<span class="sr-only"> {tag.toLowerCase()}</span>
				</button>
			{/if}
		</div>
	{/if}
	{#if side === 'client' && projectId && !isStudioComment(c) && c.status === 'changed'}
		<VerdictButtons {projectId} commentId={c.id} label={tag} checked={c.pending_verdict} {onreopen} {onchanged} />
	{/if}
	{#if side === 'studio'}
		<!-- slice C: snapshot thumb, slice E: studio card actions (one line each) -->
		{#if c.number != null && !unsent}<SnapshotThumb comment={c} />{/if}
		{#if isStudioComment(c)}<StudioCardActions comment={c} />{/if}
		{#if onlog && projectId && isStudioComment(c) && c.side === 'client' && c.status === 'addressed' && c.addressed_in === versionId}
			<VerdictButtons {projectId} commentId={c.id} label={tag} mode="log" {onlog} />
		{/if}
		{#if isStudioComment(c) && c.logged_by}
			<p class="muted small">Logged by {c.logged_by.name}</p>
		{/if}
	{/if}
</article>

<style>
	.card-comment {
		display: grid;
		gap: var(--space-1);
		padding: var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		background: var(--surface-1);
	}
	.card-comment.selected {
		border: 2px solid var(--accent);
	}
	.card-comment.unsent {
		border-style: dashed;
	}
	.card-comment.selected.unsent {
		border-style: solid;
	}
	.open {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-1) var(--space-2);
		align-items: baseline;
		min-height: 44px;
		padding: 0;
		background: none;
		border: 0;
		color: var(--text);
		text-align: left;
		cursor: pointer;
	}
	.tag {
		font-weight: 700;
		color: var(--text-strong);
	}
	.who {
		font-weight: 600;
	}
	.mark {
		font-size: 0.85rem;
	}
	.body {
		margin: 0;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	.status {
		margin: 0;
		font-size: 0.9rem;
		color: var(--text-2);
	}
	.dot {
		font-size: 0.6rem;
	}
	.conflict {
		color: var(--warning);
	}
	.small {
		margin: 0;
		font-size: 0.85rem;
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.btn.small {
		min-height: 44px;
	}
</style>
