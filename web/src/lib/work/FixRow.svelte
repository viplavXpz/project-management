<script lang="ts">
	/**
	 * One client comment to fix: the frame large enough to read, the comment in full, where it
	 * came from, and the same status dropdown as a task; "Pass on…" and "Open frame" are in its "..." menu. "Done" means "made, waiting for the next
	 * version": the client sees it fixed only once the version is shared. A done fix folds to one
	 * line. No client name except those who disagree (the artist's card shows a dispute, M3), and
	 * never an artist name.
	 */
	import BoardThumb from '$lib/review/BoardThumb.svelte';
	import OverflowMenu from '$lib/ui/OverflowMenu.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { fixPlaceLabel, inDraftLabel, fixSourceLabel, FIX_OPTIONS, type FixState } from './labels';
	import { handedOverLine } from './pass-on-rules';
	import type { WorkFixData } from './types';

	let {
		fix,
		state,
		busy = false,
		error = '',
		onstate,
		onpass
	}: {
		fix: WorkFixData;
		state: FixState;
		busy?: boolean;
		error?: string;
		onstate: (to: FixState) => void;
		/** Opens Pass on for this comment. */
		onpass: () => void;
	} = $props();

	const place = $derived(fixPlaceLabel(fix));
	const text = $derived(fix.no_text ? 'No text. Look at the frame.' : fix.body);
	const inDraft = $derived(fix.in_draft ?? null);
	const done = $derived(state === 'done' || !!inDraft);
	const disputed = $derived(fix.disputed_by ?? []);
	const menu = $derived([
		...(!inDraft && !done && fix.can_pass_on ? [{ label: 'Pass on…', onselect: onpass }] : []),
		{ label: 'Open frame', href: fix.link }
	]);
</script>

<article class="fix" class:done id="item-{fix.comment_id}" data-work-fix={fix.comment_id} aria-label={`${place}${inDraft ? `, ${inDraftLabel(inDraft)}` : done ? ', done' : ''}`}>
	{#if !done}
		<div class="thumb">
			<BoardThumb projectId={fix.project.id} commentId={fix.comment_id} hasSnapshot={fix.has_snapshot} alt={place} />
		</div>
	{/if}
	<div class="text">
		<h3 data-focus-title class="body" class:clamp={done}>{text}</h3>
		<p class="meta">
			{place}{#if fix.milestone_name}, {fix.milestone_name}{/if}{#if fix.status === 'reopened'}, reopened{/if}
			<span data-testid="fix-source">{fixSourceLabel(fix.recorded)}</span>
		</p>
		{#if fix.handed_over}<p class="hint" data-testid="fix-handed-over">{handedOverLine(fix.handed_over)}</p>{/if}
		{#if disputed.length > 0}
			<p class="dispute" data-testid="fix-disputed">
				{disputed.join(' and ')} {disputed.length === 1 ? 'disagrees' : 'disagree'} with this comment. Check with the Lead Artist before you change it.
			</p>
		{/if}
		<div class="controls" data-guide="fix-status">
			{#if inDraft}<p class="hint" data-testid="fix-in-draft">{inDraftLabel(inDraft)}</p>{:else}<Status
					kind={state}
					label={`Status of ${place}`}
					options={FIX_OPTIONS.map((o) => o.value)}
					disabled={busy}
					onchange={(k) => onstate(k as FixState)}
				/>{/if}
			<OverflowMenu label="More for {place}" items={menu} />
		</div>
		{#if done && !inDraft}<p class="hint" data-testid="fix-done-hint">Done, waiting for the next version</p>{/if}
		{#if error}<p class="error" role="alert">{error}</p>{/if}
	</div>
</article>

<style>
	.fix {
		display: grid;
		grid-template-columns: minmax(0, 224px) minmax(0, 1fr);
		gap: var(--space-5);
		padding: var(--space-4);
		border-bottom: 1px solid var(--border);
		align-items: start;
	}
	.fix.done {
		grid-template-columns: minmax(0, 1fr);
		padding: var(--space-3) var(--space-4);
	}
	.fix:target {
		outline: 2px solid var(--focus);
		scroll-margin-top: 5rem;
	}
	/* A readable frame: the snapshot at 16:9 over the whole column, not a 80 px chip. Without one the
	   small "No preview" tile stays small (UI audit 23 Dec, 33). */
	.thumb :global([data-testid='board-thumb']:not([data-empty])) {
		display: block;
		width: 100%;
		height: auto;
		aspect-ratio: 16 / 9;
		border-radius: var(--radius-input);
		overflow: hidden;
	}
	.thumb :global(img) {
		width: 100%;
		height: 100%;
		object-fit: contain;
		background: var(--stage);
	}
	.text {
		display: grid;
		gap: var(--space-2);
		min-width: 0;
	}
	.body {
		margin: 0;
		font: var(--t-head);
		color: var(--text-strong);
		white-space: pre-wrap;
	}
	.body.clamp {
		font: var(--t-strong);
		display: -webkit-box;
		-webkit-line-clamp: 1;
		line-clamp: 1;
		-webkit-box-orient: vertical;
		overflow: hidden;
		white-space: normal;
	}
	.meta,
	.hint {
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	.meta span::before {
		content: ' · ';
	}
	.dispute {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--warning);
	}
	.error {
		margin: 0;
		color: var(--danger);
		font: var(--t-label);
		font-weight: 400;
	}
	.controls {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-4);
		margin-top: var(--space-2);
	}
	@media (max-width: 767px) {
		.fix {
			grid-template-columns: minmax(0, 1fr);
			gap: var(--space-3);
		}
	}
</style>
