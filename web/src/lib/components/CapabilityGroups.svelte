<script lang="ts">
	import { onMount } from 'svelte';
	import { LEAD_CAPS, LEAD_NOTE, capHelp } from '$lib/admin/cap-help';
	import type { components } from '$lib/api/schema';
	import Icon from '$lib/ui/Icon.svelte';
	import { CHEVRON_DOWN, CHEVRON_RIGHT } from '$lib/ui/icons';

	type Group = components['schemas']['CapGroup'];

	let {
		groups,
		selected = $bindable([]),
		fixed = false,
		flagged = {},
		changed = []
	}: {
		groups: Group[];
		selected: string[];
		/** A built-in role's boxes: shown as they are, in the tab order, and refuse a change
		 *  (`aria-disabled`, not `disabled`, so they are read out and reached). */
		fixed?: boolean;
		/** A permission that hands over the keys (key to a short warning, said under its label). */
		flagged?: Record<string, string>;
		/** Keys whose box differs from what was saved: marked "changed". */
		changed?: string[];
	} = $props();

	// On a phone each group folds under its name (with "3 of 7 on"), so the page is not one long
	// column of ticks; a wide screen shows every group, as before.
	let phone = $state(false);
	let opened = $state<Record<string, boolean>>({});
	onMount(() => {
		const q = matchMedia('(max-width: 767px)');
		const sync = () => (phone = q.matches);
		sync();
		q.addEventListener('change', sync);
		return () => q.removeEventListener('change', sync);
	});
	const isOpen = (g: Group) => !phone || !!opened[g.group] || g.caps.some((c) => changed.includes(c.key));
	const on = (g: Group) => g.caps.filter((c) => selected.includes(c.key)).length;
</script>

<div class="groups" class:fixed>
	{#if groups.some((g) => g.caps.some((c) => LEAD_CAPS.includes(c.key)))}<p class="lead-note" data-testid="lead-note">{LEAD_NOTE}</p>{/if}
	{#each groups as group (group.group)}
		<fieldset>
			<legend>
				{#if phone}
					<button type="button" class="fold" aria-expanded={isOpen(group)} onclick={() => (opened[group.group] = !isOpen(group))}>
						<Icon path={isOpen(group) ? CHEVRON_DOWN : CHEVRON_RIGHT} size={16} />{group.group}
						<span class="count">{on(group)} of {group.caps.length} on</span>
					</button>
				{:else}{group.group}{/if}
			</legend>
			<div class="caps" hidden={!isOpen(group)}>
			{#each group.caps as cap (cap.key)}
				<label class="cap">
					<input
						type="checkbox"
						value={cap.key}
						bind:group={selected}
						aria-disabled={fixed ? 'true' : undefined}
						onclick={(e) => {
							if (fixed) e.preventDefault();
						}}
					/>
					<span>{cap.label}{#if changed.includes(cap.key)} <em class="chg">changed</em>{/if}{#if capHelp(cap.key)}<small class="help">{capHelp(cap.key)}</small>{/if}{#if flagged[cap.key]}<small class="flag">{flagged[cap.key]}</small>{/if}</span>
				</label>
			{/each}
			</div>
		</fieldset>
	{/each}
</div>

<style>
	/* The whole row, above the groups. */
	.lead-note {
		grid-column: 1 / -1;
		margin: 0 0 var(--space-2);
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	/* UX 4.3: a fixed role's boxes look as they are: ticked and not changeable. */
	.fixed .cap {
		cursor: default;
	}
	.fixed .cap input {
		opacity: 0.45;
		cursor: not-allowed;
	}
	.chg {
		font-style: normal;
		font-size: 0.85em;
		color: var(--text-2);
	}
	.help {
		display: block;
		color: var(--text-2);
		font: var(--t-label);
		font-weight: 400;
	}
	.fold {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		min-height: var(--hit);
		padding: 0 var(--space-1);
		border: 0;
		background: none;
		color: inherit;
		font: inherit;
		cursor: pointer;
	}
	.count {
		margin-inline-start: var(--space-2);
		color: var(--text-2);
		font: var(--t-label);
		font-weight: 400;
	}
	.caps[hidden] {
		display: none;
	}
	.flag {
		display: block;
		color: var(--warning);
		font: var(--t-label);
		font-weight: 400;
	}
	.groups {
		display: grid;
		gap: var(--space-4);
		grid-template-columns: repeat(auto-fill, minmax(min(100%, 18rem), 1fr));
	}
	fieldset {
		margin: 0;
		padding: var(--space-3) var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
	}
	legend {
		padding: 0 var(--space-2);
		color: var(--text-strong);
		font-weight: 600;
	}
	.cap {
		display: flex;
		align-items: flex-start;
		gap: var(--space-2);
		min-height: var(--hit);
		padding: var(--space-1) 0;
		cursor: pointer;
	}
	.cap:has(input[aria-disabled='true']) {
		cursor: default;
		color: var(--text-2);
	}
	/* The box is the kit's 24 px (tokens.css); 44 px row, box at the first line. */
	.cap input {
		flex: none;
		margin: var(--space-1) 0 0;
	}
	/* On a phone a group is a row under a line, not a box: folded, an outlined box with its heading on
	   the edge looked as if its content had failed to load (UI audit 23 Dec, 60). */
	@media (max-width: 767px) {
		.groups {
			gap: 0;
		}
		fieldset {
			padding: 0 0 var(--space-2);
			border: 0;
			border-bottom: 1px solid var(--border);
			border-radius: 0;
		}
		fieldset:has(> .caps[hidden]) {
			padding-bottom: 0;
		}
		legend {
			float: left;
			width: 100%;
			padding: 0;
		}
		.caps {
			clear: both;
		}
	}
</style>
