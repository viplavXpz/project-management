<script lang="ts" module>
	import type { Snippet } from 'svelte';
	import type { Option } from '../types';

	/** One thing the bar can change on every ticked row. */
	export interface BulkField {
		id: string;
		/** "Status", "Follow-up", "Owner", "List" */
		label: string;
		/** The button on the bar, in the words of what it does ("Change status", "Set follow-up", "Change owner", "Move to a list"). Default "Change {label}". */
		actionLabel?: string;
		kind: 'choice' | 'date';
		options?: Option[];
		/** Offer "No owner" and the like; picks the empty value ''. */
		emptyLabel?: string;
		/** Draws the field's own picker (Status asks for a date or a reason there). Call `done` with the value to apply. */
		editor?: Snippet<[{ done: (value: unknown) => void; cancel: () => void }]>;
		/** The chosen value in words ("Not interested"). */
		describe?: (value: unknown) => string;
		/** The sentence for the confirmation; the page can ask the server first (Owner: "Moves 4 people at Brightleaf to Rina"). */
		confirmText?: (count: number, value: unknown) => ConfirmWords | Promise<ConfirmWords>;
	}

	/** The question, or the question and a warning under it. */
	/** The confirm's words; `confirmLabel` replaces "Change" (the market question says "Give it"). */
	export type ConfirmWords = string | { title: string; note?: { text: string; testid: string }; confirmLabel?: string };

	/** Bulk bars up on a phone's screen now. Something else at the screen's foot (the sales "call not
	 *  logged yet" banner) folds into the bar's top row then, into `#bulk-chip-slot` (round 7, 6.3:
	 *  the bar, the banner and the bottom menu left about three rows of the list). */
	export const bulkBarUp = $state({ phone: 0 });

	export interface BulkResult {
		changed: number;
		requested: number;
		left_out?: { reason: string; count: number; message: string }[];
		undo_id?: string | null;
	}
</script>

<script lang="ts">
	/**
	 * What appears when rows are ticked: "N selected", "Select all 312 matching", one button for each
	 * thing that can be changed ("Change status", "Set follow-up", "Change owner", "Move to a list";
	 * the same pickers as a cell) and Clear. It sits in one place at
	 * the foot of the table and never moves when the count changes: the count has a fixed width,
	 * and the buttons stand in the same order whatever is shown after them. One row on a laptop
	 * (UI audit, 23 Dec): Clear is a small X beside the count, not a line of its own; on a small
	 * laptop (under 1600 px) each button is named by its field alone, so that row holds. Two rows on a
	 * phone (round 3, ui no. 1: it took a third of the window): the count, X and "Select all 11",
	 * then the buttons side by side, each named by its field alone ("Status", "List").
	 */
	import { untrack } from 'svelte';
	import Icon from '../Icon.svelte';
	import { CLOSE } from '../icons';
	import ActionButton from '../ActionButton.svelte';
	import { bulkWords } from './bulk';
	import { confirmAction } from '../confirm.svelte';
	import DatePicker from '../DatePicker.svelte';
	import Field from '../Field.svelte';
	import Popover from '../Popover.svelte';
	import Select from '../Select.svelte';
	import { toast } from '../toast.svelte';

	let {
		count,
		matching = null,
		allMatching = false,
		fields,
		noun = 'people',
		limit = 1000,
		onselectall,
		onclear,
		onapply,
		onundo,
		extra
	}: {
		/** Rows ticked (or, with `allMatching`, the matching rows). */
		count: number;
		matching?: number | null;
		allMatching?: boolean;
		fields: BulkField[];
		noun?: string;
		limit?: number;
		onselectall: () => void;
		onclear: () => void;
		/** Sends the one change; throws Error(sentence) when refused. */
		onapply: (field: BulkField, value: unknown) => Promise<BulkResult>;
		/** Puts every row of that change back. */
		onundo?: (result: BulkResult) => Promise<void> | void;
		/** More actions on the ticked rows, after the field buttons (People: "Find numbers and emails"). */
		extra?: Snippet;
	} = $props();

	const n = (v: number) => v.toLocaleString('en-GB');
	/** The field whose panel is open ('' none). */
	let openId = $state('');
	let value = $state<string>('');
	let busy = $state(false);
	let error = $state('');

	/** The bar itself: on a phone a panel opens above it, never over its count (round 5, 8.11). */
	let bar: HTMLElement | undefined = $state();
	let phone = $state(false);
	$effect(() => {
		const q = window.matchMedia('(max-width: 767px)');
		const set = () => (phone = q.matches);
		set();
		q.addEventListener('change', set);
		return () => q.removeEventListener('change', set);
	});

	$effect(() => {
		if (!phone || count <= 0) return;
		untrack(() => (bulkBarUp.phone += 1));
		return () => untrack(() => (bulkBarUp.phone -= 1));
	});

	const tooMany = $derived(count > limit);
	const canSelectAll = $derived(!allMatching && matching !== null && matching > count);

	const words = bulkWords;
	function toggle(id: string, on: boolean) {
		if (on) (openId = id), (value = ''), (error = '');
		else if (openId === id) openId = '';
	}

	async function apply(field: BulkField, v: unknown) {
		if (busy) return;
		error = '';
		busy = true;
		try {
			const words = field.confirmText
				? await field.confirmText(count, v)
				: `Change the ${field.label.toLowerCase()} of ${n(count)} ${noun} to ${field.describe ? field.describe(v) : String(v === '' || v == null ? 'empty' : v)}?`;
			const { title, note, confirmLabel } = typeof words === 'string' ? { title: words, note: undefined, confirmLabel: undefined } : words;
			// The only Undo is the toast's, for a few seconds (UX round 2, no. 9: "You can undo it for a
			// day" promised a lasting one).
			const ok = await confirmAction({ title, note, confirmLabel: confirmLabel ?? 'Change', body: onundo ? 'Undo is on the message that follows, for a few seconds.' : undefined });
			if (!ok) return;
			const r = await onapply(field, v);
			openId = '';
			value = '';
			const out = (r.left_out ?? []).filter((l) => l.count > 0);
			const left = out.map((l) => `${n(l.count)} of ${n(r.requested)} ${l.message} and ${l.count === 1 ? 'was' : 'were'} left as ${l.count === 1 ? 'it is' : 'they are'}`).join('. ');
			const said = `${field.label} changed for ${n(r.changed)} ${noun}.${left ? ` ${left}.` : ''}`;
			toast(said, r.undo_id && onundo ? { undo: () => void onundo(r) } : 'ok');
		} catch (e) {
			error = e instanceof Error && e.message ? e.message : 'That could not be changed. Try again.';
		} finally {
			busy = false;
		}
	}
</script>

{#if count > 0}
<div class="anchor">
	<div class="bulk" role="region" aria-label="Selected rows" data-testid="bulk-bar" bind:this={bar}>
		<div class="who">
			<p class="count" role="status" aria-live="polite" data-testid="bulk-count">{n(count)} selected</p>
			<button type="button" class="btn quiet icon" aria-label="Clear selection" title="Clear selection" onclick={onclear} data-testid="bulk-clear"><Icon path={CLOSE} /></button>
		</div>
		{#if phone}<span class="slot" id="bulk-chip-slot" data-testid="bulk-chip-slot"></span>{/if}
		{#each fields as field (field.id)}
			<Popover open={openId === field.id} onOpenChange={(o) => toggle(field.id, o)} label={words(field)} align="start" side="top" anchor={phone ? bar : null} class="bulk-pop">
				{#snippet trigger({ props })}
					<button {...props} type="button" class="btn quiet" data-testid={`bulk-${field.id}`}><span class="long">{words(field)}</span><span class="short">{field.label}</span></button>
				{/snippet}
				<div class="panel">
					{#if tooMany}
						<p class="warn">That is more than {n(limit)} at once. Narrow the filter first, then select again.</p>
					{:else}
						{#if field.editor}
							{@render field.editor({ done: (v) => void apply(field, v), cancel: () => (openId = '') })}
						{:else if field.kind === 'choice'}
							<!-- Its label is the box's visible heading (round 5, 8.11). -->
							<Field label={`New ${field.label.toLowerCase()}`} width="full" id={`bulk-value-${field.id}`}>
								{#snippet children(a)}<Select {value} options={[...(field.emptyLabel ? [{ value: '', label: field.emptyLabel }] : []), ...(field.options ?? [])]} placeholder="Choose…" onValueChange={(v) => (value = v)} {...a.kit} />{/snippet}
							</Field>
							<ActionButton action={{ label: 'Apply', onclick: () => void apply(field, value), busy, reason: value === '' && !field.emptyLabel ? 'Choose a value first.' : undefined, testid: 'bulk-apply' }} />
						{:else}
							<!-- The same labelled box and Apply as Status (round 6, 8.3): with no day chosen the
							     button says what it does, "Clear the day", in the quiet look. -->
							<Field label={`New ${field.label.toLowerCase()} day`} width="full" id={`bulk-value-${field.id}`}>
								{#snippet children(a)}<DatePicker bind:value label={`New ${field.label.toLowerCase()} day`} clearable {...a.kit} />{/snippet}
							</Field>
							<ActionButton
								look={value === '' ? 'quiet' : 'main'}
								action={{ label: value === '' ? 'Clear the day' : 'Apply', onclick: () => void apply(field, value === '' ? null : value), busy, testid: 'bulk-apply' }}
							/>
						{/if}
						{#if error}<p class="warn" role="alert">{error}</p>{/if}
					{/if}
				</div>
			</Popover>
		{/each}
		{#if extra}{@render extra()}{/if}
		{#if canSelectAll}
			<!-- One span round the words: the button is a flex box, so a bare text and a span were two
			     items with a gap between them, and the underline broke there (round 4, ui no. 13). -->
			<button type="button" class="btn text all" onclick={onselectall} data-testid="bulk-all"><span>Select all {n(matching ?? 0)}<span class="wide">{' '}matching</span></span></button>
		{/if}
		{#if allMatching}<span class="note" data-testid="bulk-all-note">All {n(count)} matching are selected.</span>{/if}
		<span class="break" aria-hidden="true"></span>
	</div>
</div>
{/if}

<style>
	/* A line of no height at the table's foot: the bar floats over the grid's last rows, so it
	   adds no height to the page (no page scroll when it appears) and never moves. */
	.anchor {
		position: relative;
		height: 0;
	}
	.bulk {
		position: absolute;
		inset-inline: var(--space-3);
		bottom: var(--space-4);
		z-index: var(--z-sticky);
		display: flex;
		align-items: center;
		gap: var(--space-2) var(--space-3);
		min-height: 56px;
		flex-wrap: wrap;
		padding: var(--space-2) var(--space-3) var(--space-2) var(--space-4);
		background: var(--surface-2);
		border: 1px solid var(--control-line);
		border-radius: var(--radius-card);
		box-shadow: var(--shadow-float);
		overflow: hidden;
	}
	/* The row break is a phone's only. */
	.break,
	.short {
		display: none;
	}
	/* A small laptop: one line (29 Dec). The short words, and the buttons closer together. */
	@media (max-width: 1599.98px) {
		.bulk {
			column-gap: var(--space-1);
		}
		.long {
			display: none;
		}
		.short {
			display: inline;
		}
	}
	/* The count and its Clear (X) keep one width, so the buttons after them never move. */
	.who {
		flex: none;
		display: flex;
		align-items: center;
		gap: var(--space-1);
		width: calc(14ch + var(--hit-icon) + var(--space-1));
	}
	.count {
		flex: 1 1 auto;
		min-width: 0;
		margin: 0;
		font: var(--t-strong);
		color: var(--text-strong);
		font-variant-numeric: tabular-nums;
		white-space: nowrap;
	}
	.note {
		font: var(--t-strong);
		color: var(--text-strong);
		white-space: nowrap;
	}
	.panel {
		display: grid;
		gap: var(--space-3);
		width: min(340px, 80vw);
	}
	/* Apply as wide as its words, as on Status (round 6, 8.3: a full-width orange bar). */
	.panel > :global(.btn) {
		justify-self: start;
	}
	/* The panel's X on the line of its label ("New status ✕"), not on a row of its own (round 6,
	   8.3 / ui no. 17: a 40 px band holding only the X on a phone). The label line is as tall as
	   the X, so the two share a middle. */
	:global(.ui-popover.bulk-pop) {
		position: relative;
	}
	:global(.ui-popover.bulk-pop > .ui-popover__bar) {
		position: absolute;
		top: var(--space-2);
		right: var(--space-2);
		margin: 0;
	}
	.panel > :global(.fld:first-child > label),
	.panel > .warn:first-child {
		display: flex;
		align-items: center;
		min-height: calc(var(--hit-icon) - var(--space-4));
		padding-inline-end: calc(var(--hit-icon) + var(--space-1));
	}
	.warn {
		margin: 0;
		color: var(--text);
	}
	/* A phone (Select on the list): the bar floats over the foot of the window, above the bottom
	   menu, since the list itself has no foot in view; and above the "call not logged yet" banner
	   while it shows (`--wrapup-space`, its height: round 4, ui no. 2, it hid the bar's buttons). */
	@media (max-width: 767px) {
		.bulk {
			position: fixed;
			inset-inline: var(--space-2);
			/* The banner stands 16 px up and writes its height and 8; 16 more leaves 8 between. */
			bottom: calc(var(--bottom-bar-space) + max(var(--space-2), calc(var(--wrapup-space, 0px) + var(--space-4))));
			gap: var(--space-1) var(--space-2);
			padding: var(--space-1) var(--space-2) var(--space-2) var(--space-3);
		}
		/* First row: the count, its X and "Select all 11"; the break sends the buttons to the second. */
		.who {
			order: -2;
			width: auto;
		}
		.all,
		.note {
			order: -1;
			margin-inline-start: auto;
		}
		/* A chip folded in from the foot of the screen, after the count, cut rather than wrapped. */
		.slot {
			order: -2;
			display: flex;
			flex: 0 1 auto;
			min-width: 0;
		}
		.slot:empty {
			display: none;
		}
		.break {
			display: block;
			order: -1;
			flex-basis: 100%;
			height: 0;
		}
		.wide {
			display: none;
		}
		/* Status, Next action, Rep and List side by side on one row (round 4, ui no. 3: Rep pushed
		   List onto a third). */
		.bulk .btn.quiet:not(.icon) {
			padding-inline: 10px;
		}
	}
</style>
