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
	 * Columns: name, `detail`, `date`, `status`, `action`, menu; a column exists when its prop is
	 * given. Give every row of one list the same props ('' or [] keeps an empty cell), so they line
	 * up.
	 */
	import type { Snippet } from 'svelte';
	import ActionButton from './ActionButton.svelte';
	import OverflowMenu from './OverflowMenu.svelte';
	import type { Action, MenuEntry } from './types';

	let { name, href, onopen, detail, date, status, action, menu, lead, selected = false, dense = false, id, testid }: {
		name: string;
		/** Where the name leads. */
		href?: string;
		/** Or what pressing it does (opens the side panel). */
		onopen?: () => void;
		/** A sentence, or a snippet with an InlineEdit. */
		detail?: string | Snippet;
		date?: string | Snippet;
		status?: Snippet;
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
	} = $props();

	const columns = $derived(
		[
			lead && 'var(--hit)',
			'minmax(0, 1.3fr)',
			detail !== undefined && 'minmax(0, 1.6fr)',
			date !== undefined && 'minmax(0, 7.5rem)',
			status && 'minmax(0, 9rem)',
			action !== undefined && 'minmax(0, 11rem)',
			menu && 'var(--hit)'
		]
			.filter(Boolean)
			.join(' ')
	);
</script>

<li class="row" class:selected class:dense class:opens={href || onopen} class:has-menu={menu} class:has-lead={lead} {id} data-testid={testid} style:--columns={columns}>
	{#if lead}<div class="lead">{@render lead()}</div>{/if}
	<div class="name">
		{#if href}<a {href} aria-current={selected ? 'true' : undefined}>{name}</a>
		{:else if onopen}<button type="button" aria-expanded={selected} onclick={onopen}>{name}</button>
		{:else}<span>{name}</span>{/if}
	</div>
	{#if detail !== undefined}<div class="detail">{#if typeof detail === 'string'}{detail}{:else}{@render detail()}{/if}</div>{/if}
	{#if date !== undefined}<div class="date num">{#if typeof date === 'string'}{date}{:else}{@render date()}{/if}</div>{/if}
	{#if status}<div class="status">{@render status()}</div>{/if}
	{#if action !== undefined}<div class="action">{#if action}<ActionButton {action} look="quiet" />{/if}</div>{/if}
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
		padding: var(--space-1) 0;
		border-bottom: 1px solid var(--border);
		scroll-margin-top: calc(var(--top) + var(--space-4));
		transition: background-color var(--fast);
	}
	.dense {
		min-height: var(--row-dense);
		padding: 0;
	}
	.opens:hover {
		background: var(--surface-1);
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
		padding-left: var(--space-3);
	}
	.row:target {
		outline: 2px solid var(--focus);
	}
	.name {
		min-width: 0;
		hyphens: auto;
		overflow-wrap: anywhere;
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.name a,
	.name button {
		display: inline;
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
	/* Two lines: name and status, then detail and date; the button gets its own line. */
	@media (max-width: 767px) {
		.row {
			grid-template-columns: minmax(0, 1fr) fit-content(55%);
			grid-template-areas: 'name status' 'detail date' 'action action';
			gap: 0 var(--space-3);
			align-content: center;
			padding: var(--space-2) 0;
		}
		.has-menu {
			grid-template-columns: minmax(0, 1fr) fit-content(55%) var(--hit);
			grid-template-areas: 'name status menu' 'detail date menu' 'action action action';
		}
		.has-lead {
			grid-template-columns: var(--hit) minmax(0, 1fr) fit-content(55%);
			grid-template-areas: 'lead name status' 'lead detail date' 'action action action';
		}
		.has-lead.has-menu {
			grid-template-columns: var(--hit) minmax(0, 1fr) fit-content(55%) var(--hit);
			grid-template-areas: 'lead name status menu' 'lead detail date menu' 'action action action action';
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
			justify-self: end;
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
