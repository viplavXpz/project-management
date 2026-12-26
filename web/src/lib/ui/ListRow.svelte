<script lang="ts">
	/**
	 * ListRow: one thing on one line (two on a phone). The name is the link or button and its hit
	 * area covers the row; the cells that can be used (InlineEdit, Status, the action, "...") lie
	 * above it. Goes inside a `List`.
	 *
	 * ```svelte
	 * <ListRow name="Modelling" onopen={() => panel.open(m.id)} selected={panel.id === m.id}
	 *   detail="Arjun, 22 to 29 Nov" date="Sun 29 Nov" menu={[{ label: 'Move up', onselect: up }]}>
	 *   {#snippet status()}<Status kind="late" text="3 days late" />{/snippet}
	 * </ListRow>
	 * ```
	 *
	 * `tone` puts a coloured dot before the name (red fix, orange your move, blue waiting on the client,
	 * green on track; none when unset); `toneWord` says it in words on hover and to screen readers. The name is plain bold text, never underlined; the row lightens
	 * on hover. `action` is always a quiet small button, never orange.
	 *
	 * Columns: `lead`, name, `detail`, `date`, `status`, `action`, `menu`; a column exists when its
	 * prop is given. Give every row of one list the same props ('' or [] keeps an empty cell), so
	 * they line up. The columns are named: `List`'s `columns` ({ name: 'Person', detail: 'Next
	 * step', status: 'Status', ... }) draws a heading row over the same grid (list-columns.ts has
	 * the one template); give `List` and the rows the same `statusWidth` when it is not the default.
	 *
	 * `compact` (Today's rows) is for a list read at a glance and called from: on a phone the row
	 * is two short lines (the name and its date, the detail, each cut to one line) with the
	 * `action` as a round 44 px button at the right (its words stay as the button's name), and no
	 * status; from 768 px up nothing changes.
	 */
	import type { Snippet } from 'svelte';
	import ActionButton from './ActionButton.svelte';
	import OverflowMenu from './OverflowMenu.svelte';
	import { columnTemplate } from './list-columns';
	import type { Action, MenuEntry } from './types';

	let { name, href, onopen, tone, toneWord, detail, next, date, status, action, menu, lead, statusWidth = '9rem', dateWidth = '7.5rem', selected = false, dense = false, compact = false, dim = false, id, testid, guide }: {
		name: string;
		/** Where the name leads. */
		href?: string;
		/** Or what pressing it does (opens the side panel). */
		onopen?: () => void;
		/** A dot before the name for the kind of item. */
		tone?: 'red' | 'orange' | 'blue' | 'green';
		/** What the dot means in words (the dot's `title`, and read out to screen readers). A dot with
		 *  no word stays hidden from them: give one wherever the colour carries a meaning. */
		toneWord?: string;
		/** A sentence, or a snippet with an InlineEdit. */
		detail?: string | Snippet;
		/** A second text column after the detail ("Next" on Projects). */
		next?: string | Snippet;
		date?: string | Snippet;
		status?: Snippet;
		/** The status column's width, the same on every row of a list: wider where a pill has more
		 *  words ("Behind on follow-ups"); a pill is never cut. */
		statusWidth?: string;
		/** As `statusWidth`, for the date column (default 7.5rem). */
		dateWidth?: string;
		/** The row's own button. */
		action?: Action | null;
		/** The "..." items; the menu is named "More for {name}". */
		menu?: MenuEntry[];
		/** A 44 px cell before the name: a thumbnail, initials, an unread dot. */
		lead?: Snippet;
		/** This row is open in the side panel. */
		selected?: boolean;
		/** 44 px rows, for long studio lists. */
		dense?: boolean;
		/** One compact line pair with a round action on a phone (Today); no change from 768 px. */
		compact?: boolean;
		/** Dimmed (a hidden status): the row stays a list item, so the list keeps its count (review 13.4). */
		dim?: boolean;
		/** The row's id, for a deep link. */
		id?: string;
		testid?: string;
		/** The `data-guide` mark a walk-through points at. */
		guide?: string;
	} = $props();

	/** The same template as `List`'s heading row (list-columns.ts). */
	const columns = $derived(columnTemplate({ lead: !!lead, detail: detail !== undefined, next: next !== undefined, date: date !== undefined, status: !!status, action: action !== undefined, menu: !!menu }, statusWidth, dateWidth));
</script>

<li class="row" class:selected class:dim class:dense class:compact class:opens={href || onopen} class:has-menu={menu} class:has-lead={lead} {id} data-testid={testid} data-guide={guide} style:--columns={columns}>
	{#if lead}<div class="lead">{@render lead()}</div>{/if}
	<div class="name">
		{#if tone}
			{#if toneWord}<span class="dot {tone}" title={toneWord}></span><span class="sr-only">{toneWord}: </span>
			{:else}<span class="dot {tone}" aria-hidden="true"></span>{/if}
		{/if}
		{#if href}<a {href} aria-current={selected ? 'true' : undefined}>{name}</a>
		{:else if onopen}<button type="button" aria-expanded={selected} onclick={onopen}>{name}</button>
		{:else}<span>{name}</span>{/if}
	</div>
	{#if detail !== undefined}<div class="detail">{#if typeof detail === 'string'}{detail}{:else}{@render detail()}{/if}</div>{/if}
	{#if next !== undefined}<div class="next">{#if typeof next === 'string'}{next}{:else}{@render next()}{/if}</div>{/if}
	{#if date !== undefined}<div class="date num">{#if typeof date === 'string'}{date}{:else}{@render date()}{/if}</div>{/if}
	{#if status}<div class="status">{@render status()}</div>{/if}
	{#if action !== undefined}<div class="action">{#if action}<ActionButton {action} look="quiet" class="small" />{/if}</div>{/if}
	{#if menu}<div class="menu">{#if menu.length}<OverflowMenu label="More for {name}" items={menu} />{/if}</div>{/if}
</li>

<style>
	.row.dim {
		opacity: 0.6;
	}
	.row {
		position: relative;
		display: grid;
		grid-template-columns: var(--columns);
		gap: 0 var(--space-4);
		align-items: center;
		min-height: var(--row);
		padding: var(--space-3) var(--space-4);
		border-bottom: 1px solid var(--border);
		scroll-margin-top: calc(var(--top) + var(--space-4));
		transition: background-color var(--fast);
	}
	.dense {
		min-height: var(--row-dense);
		padding-block: var(--space-1);
	}
	.opens:hover {
		background: var(--surface-2);
	}
	/* Selected has an edge too: surfaces vanish in forced colours. */
	.selected,
	.selected:hover {
		background: var(--surface-2);
	}
	.selected::before {
		content: '';
		position: absolute;
		inset: 0 auto 0 0;
		border-left: 2px solid var(--text-strong);
	}
	.selected .name {
		padding-left: var(--space-1);
	}
	.row:target {
		outline: 2px solid var(--focus);
	}
	.name {
		display: flex;
		align-items: baseline;
		gap: var(--space-2);
		min-width: 0;
		hyphens: manual;
		overflow-wrap: anywhere;
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.dot {
		flex: none;
		align-self: center;
		width: 8px;
		height: 8px;
		border-radius: 50%;
		background: var(--text-2);
	}
	.dot.red {
		background: var(--danger);
	}
	.dot.orange {
		background: var(--tone-orange);
	}
	.dot.blue {
		background: var(--client);
	}
	.dot.green {
		background: var(--success);
	}
	.name a,
	.name button {
		display: inline;
		min-width: 0;
		padding: 0;
		border: 0;
		background: none;
		color: inherit;
		font: inherit;
		text-align: start;
		text-decoration: none;
		cursor: pointer;
	}
	/* The whole row is the target; usable cells lie above it. */
	.name a::after,
	.name button::after {
		content: '';
		position: absolute;
		inset: 0;
	}
	.name a:focus-visible,
	.name button:focus-visible {
		outline: none;
	}
	.name a:focus-visible::after,
	.name button:focus-visible::after {
		outline: 2px solid var(--focus);
		outline-offset: -2px;
	}
	.detail :global(:is(a, button, input, label)),
	.next :global(:is(a, button, input, label)),
	.date :global(:is(a, button, input, label)),
	.lead :global(:is(a, button, input, label)),
	.status :global(:is(a, button)),
	.action,
	.menu {
		position: relative;
		z-index: 1;
	}
	.detail {
		min-width: 0;
	}
	.date,
	.next {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.next {
		min-width: 0;
		overflow-wrap: anywhere;
	}
	/* A cell that holds words, not a date (an owner, a count): wrap its content in this for the
	   detail's own type; the date columns are small and grey. */
	:global(.ui-cell-text) {
		font: var(--t-body);
		color: var(--text);
	}
	.lead {
		display: grid;
		place-items: center;
	}
	.action {
		justify-self: end;
		max-width: 100%;
	}
	.action:empty,
	.menu:empty {
		pointer-events: none;
	}
	/* Name and status on the first line; the detail, then the date, each on a full line under it
	   (a long date beside the detail squeezed the name to a few letters); the button last. The
	   name keeps about ten letters, so it keeps whole words (round 6, 5.9: "Finished, nothing
	   added" left a list's name one word a line); the status takes its own width, up to 60%, so
	   beside a short name it stays on one line (round 7, 6.5: "Waiting for / you" beside "Alpha"),
	   and only a longer one wraps. */
	@media (max-width: 767px) {
		.row {
			grid-template-columns: minmax(min(10ch, 100%), 1fr) fit-content(60%);
			grid-template-areas: 'name status' 'detail detail' 'next next' 'date date' 'action action';
			gap: 0 var(--space-3);
			align-content: center;
			padding: var(--space-3) var(--space-3);
		}
		.has-menu {
			grid-template-columns: minmax(min(10ch, 100%), 1fr) fit-content(60%) var(--hit);
			grid-template-areas: 'name status menu' 'detail detail menu' 'next next menu' 'date date menu' 'action action action';
		}
		.has-lead {
			grid-template-columns: var(--hit) minmax(min(10ch, 100%), 1fr) fit-content(60%);
			grid-template-areas: 'lead name status' 'lead detail detail' 'lead next next' 'lead date date' 'action action action';
		}
		.has-lead.has-menu {
			grid-template-columns: var(--hit) minmax(min(10ch, 100%), 1fr) fit-content(60%) var(--hit);
			grid-template-areas: 'lead name status menu' 'lead detail detail menu' 'lead next next menu' 'lead date date menu' 'action action action action';
		}
		.lead {
			grid-area: lead;
		}
		.name {
			grid-area: name;
		}
		.compact {
			grid-template-columns: minmax(0, 1fr) auto var(--hit);
			grid-template-areas: 'name date action' 'detail detail action';
			gap: var(--space-1) var(--space-3);
			min-height: 64px;
			padding-block: var(--space-2);
		}
		.compact .status {
			display: none;
		}
		.compact .name,
		.compact .detail {
			display: block;
			overflow: hidden;
			white-space: nowrap;
			text-overflow: ellipsis;
		}
		.compact .date {
			justify-self: end;
			white-space: nowrap;
		}
		.compact .action {
			justify-self: end;
		}
		/* The round button: the words stay as its name (aria-label); what is seen is a phone (the
		   one action of a compact row is a call). */
		.compact .action > :global(.btn) {
			display: inline-grid;
			place-items: center;
			width: var(--hit);
			min-width: var(--hit);
			height: var(--hit);
			margin: 0;
			padding: 0;
			border-radius: 50%;
			font-size: 0;
		}
		.compact .action > :global(.btn)::before {
			content: '';
			width: 20px;
			height: 20px;
			background: currentColor;
			-webkit-mask: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='none' stroke='black' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'%3E%3Cpath d='M5 4h4l2 5-2.5 1.5a11 11 0 0 0 5 5L15 13l5 2v4a2 2 0 0 1-2 2A16 16 0 0 1 3 6a2 2 0 0 1 2-2'/%3E%3C/svg%3E") center / contain no-repeat;
			mask: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='none' stroke='black' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'%3E%3Cpath d='M5 4h4l2 5-2.5 1.5a11 11 0 0 0 5 5L15 13l5 2v4a2 2 0 0 1-2 2A16 16 0 0 1 3 6a2 2 0 0 1 2-2'/%3E%3C/svg%3E") center / contain no-repeat;
		}
		.detail {
			grid-area: detail;
			font: var(--t-label);
			font-weight: 400;
			color: var(--text-2);
		}
		.next {
			grid-area: next;
		}
		:global(.ui-cell-text) {
			font: var(--t-label);
			font-weight: 400;
			color: var(--text-2);
		}
		.date {
			grid-area: date;
			justify-self: start;
		}
		.status {
			grid-area: status;
			justify-self: end;
			min-width: 0;
		}
		/* A plain pill wraps onto a second line rather than being cut (a pill that is a list to
		   choose from keeps its one line and its 44 px box). */
		.status :global(span.ui-pill) {
			height: auto;
			min-height: 22px;
			padding-block: 2px;
			white-space: normal;
		}
		.status :global(span.ui-pill > span) {
			overflow: visible;
			overflow-wrap: anywhere;
		}
		.action {
			grid-area: action;
			justify-self: stretch;
		}
		.action > :global(.btn) {
			width: 100%;
			margin-top: var(--space-2);
		}
		.menu {
			grid-area: menu;
		}
	}
</style>
