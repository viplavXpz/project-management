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
	 * green on track; none when unset). The name is plain bold text, never underlined; the row lightens
	 * on hover. `action` is always a quiet small button, never orange.
	 *
	 * Columns: `lead`, name, `detail`, `date`, `status`, `action`, `menu`; a column exists when its
	 * prop is given. Give every row of one list the same props ('' or [] keeps an empty cell), so
	 * they line up. The columns are named: `List`'s `columns` ({ name: 'Person', detail: 'Next
	 * step', status: 'Status', ... }) draws a heading row over the same grid (list-columns.ts has
	 * the one template); give `List` and the rows the same `statusWidth` when it is not the default.
	 */
	import type { Snippet } from 'svelte';
	import ActionButton from './ActionButton.svelte';
	import OverflowMenu from './OverflowMenu.svelte';
	import { columnTemplate } from './list-columns';
	import type { Action, MenuEntry } from './types';

	let { name, href, onopen, tone, detail, date, status, action, menu, lead, statusWidth = '9rem', selected = false, dense = false, id, testid, guide }: {
		name: string;
		/** Where the name leads. */
		href?: string;
		/** Or what pressing it does (opens the side panel). */
		onopen?: () => void;
		/** A dot before the name for the kind of item. */
		tone?: 'red' | 'orange' | 'blue' | 'green';
		/** A sentence, or a snippet with an InlineEdit. */
		detail?: string | Snippet;
		date?: string | Snippet;
		status?: Snippet;
		/** The status column's width, the same on every row of a list: wider where a pill has more
		 *  words ("Behind on follow-ups"); a pill is never cut. */
		statusWidth?: string;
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
		/** The row's id, for a deep link. */
		id?: string;
		testid?: string;
		/** The `data-guide` mark a walk-through points at. */
		guide?: string;
	} = $props();

	/** The same template as `List`'s heading row (list-columns.ts). */
	const columns = $derived(columnTemplate({ lead: !!lead, detail: detail !== undefined, date: date !== undefined, status: !!status, action: action !== undefined, menu: !!menu }, statusWidth));
</script>

<li class="row" class:selected class:dense class:opens={href || onopen} class:has-menu={menu} class:has-lead={lead} {id} data-testid={testid} data-guide={guide} style:--columns={columns}>
	{#if lead}<div class="lead">{@render lead()}</div>{/if}
	<div class="name">
		{#if tone}<span class="dot {tone}" aria-hidden="true"></span>{/if}
		{#if href}<a {href} aria-current={selected ? 'true' : undefined}>{name}</a>
		{:else if onopen}<button type="button" aria-expanded={selected} onclick={onopen}>{name}</button>
		{:else}<span>{name}</span>{/if}
	</div>
	{#if detail !== undefined}<div class="detail">{#if typeof detail === 'string'}{detail}{:else}{@render detail()}{/if}</div>{/if}
	{#if date !== undefined}<div class="date num">{#if typeof date === 'string'}{date}{:else}{@render date()}{/if}</div>{/if}
	{#if status}<div class="status">{@render status()}</div>{/if}
	{#if action !== undefined}<div class="action">{#if action}<ActionButton {action} look="quiet" class="small" />{/if}</div>{/if}
	{#if menu}<div class="menu">{#if menu.length}<OverflowMenu label="More for {name}" items={menu} />{/if}</div>{/if}
</li>

<style>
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
		hyphens: auto;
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
	.date {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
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
	   (a long date beside the detail squeezed the name to a few letters); the button last. */
	@media (max-width: 767px) {
		.row {
			grid-template-columns: minmax(0, 1fr) fit-content(60%);
			grid-template-areas: 'name status' 'detail detail' 'date date' 'action action';
			gap: 0 var(--space-3);
			align-content: center;
			padding: var(--space-3) var(--space-3);
		}
		.has-menu {
			grid-template-columns: minmax(0, 1fr) fit-content(60%) var(--hit);
			grid-template-areas: 'name status menu' 'detail detail menu' 'date date menu' 'action action action';
		}
		.has-lead {
			grid-template-columns: var(--hit) minmax(0, 1fr) fit-content(60%);
			grid-template-areas: 'lead name status' 'lead detail detail' 'lead date date' 'action action action';
		}
		.has-lead.has-menu {
			grid-template-columns: var(--hit) minmax(0, 1fr) fit-content(60%) var(--hit);
			grid-template-areas: 'lead name status menu' 'lead detail detail menu' 'lead date date menu' 'action action action action';
		}
		.lead {
			grid-area: lead;
		}
		.name {
			grid-area: name;
		}
		.detail {
			grid-area: detail;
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
