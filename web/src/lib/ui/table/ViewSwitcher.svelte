<script lang="ts">
	/**
	 * The views above a table: the person's own, then the team's. Changing anything marks the
	 * current view "changed" with Save and Discard beside it; "Save as new view" asks for a name.
	 * Everything is a callback; the page talks to the server (`PUT/POST/PATCH/DELETE /api/sales/views`).
	 *
	 * `currentId` null is the built-in view ("All people"): it cannot be saved over, renamed or
	 * deleted; "Save as new view" is how a person keeps changes made to it.
	 */
	import ActionButton from '../ActionButton.svelte';
	import { confirmAction } from '../confirm.svelte';
	import Icon from '../Icon.svelte';
	import { CHECK, CHEVRON_DOWN } from '../icons';
	import OverflowMenu from '../OverflowMenu.svelte';
	import Popover from '../Popover.svelte';
	import type { MenuEntry } from '../types';
	import SaveViewForm from './SaveViewForm.svelte';
	import { type ViewItem, droppedSentence } from './view';

	let {
		views,
		currentId,
		builtInName,
		changed,
		canShare = false,
		droppedCount = 0,
		busy = false,
		actions = 'here',
		starters = [],
		onpick,
		onsave,
		ondiscard,
		onsaveas,
		onrename,
		ondelete,
		onshare,
		onstart
	}: {
		views: ViewItem[];
		currentId: string | null;
		/** "All people" */
		builtInName: string;
		changed: boolean;
		/** The right to share with the team and to choose where a new person starts (sales settings). */
		canShare?: boolean;
		/** Things the view named that no longer exist: said once under the switcher. */
		droppedCount?: number;
		busy?: boolean;
		/** Where "Save changes" and "Discard" stand when the view is changed: 'here' beside the switcher
		 *  (the default), or 'elsewhere' (the page draws `ViewChanged` in the row of chips, so the toolbar never moves). */
		actions?: 'here' | 'elsewhere';
		/** Ready-made views offered under "Quick views" (they open as a changed built-in view). */
		starters?: { name: string; onpick: () => void }[];
		/** null: the built-in view. */
		onpick: (id: string | null) => void;
		onsave: () => void;
		ondiscard: () => void;
		onsaveas: (name: string, team?: boolean) => void;
		onrename: (id: string, name: string) => void;
		ondelete: (id: string) => void;
		onshare: (id: string, team: boolean) => void;
		onstart: (id: string) => void;
	} = $props();

	let open = $state(false);
	let mode = $state<'list' | 'new' | { rename: string }>('list');
	let draft = $state('');
	const nothingSaved = $derived(views.length === 0);

	const current = $derived(views.find((v) => v.id === currentId));
	const mineViews = $derived(views.filter((v) => !v.team));
	const teamViews = $derived(views.filter((v) => v.team));
	const saveReason = $derived(!current ? undefined : current.can_edit ? undefined : 'Only the sales manager can save over a team view.');

	function begin(m: typeof mode, text = '') {
		mode = m;
		draft = text;
	}
	function pick(id: string | null) {
		open = false;
		onpick(id);
	}
	function submit(name: string, team: boolean) {
		if (mode === 'new') onsaveas(name, team);
		else if (typeof mode === 'object') onrename(mode.rename, name);
		mode = 'list';
		open = false;
	}
	async function remove(v: ViewItem) {
		const ok = await confirmAction({ title: `Delete the view "${v.name}"?`, body: v.team ? 'Everyone on the team loses it.' : undefined, confirmLabel: 'Delete view', danger: true });
		if (ok) ondelete(v.id);
	}
	function menuFor(v: ViewItem): MenuEntry[] {
		const out: MenuEntry[] = [];
		if (v.can_edit) out.push({ label: 'Rename', onselect: () => ((open = true), begin({ rename: v.id }, v.name)) });
		if (canShare && v.mine && !v.team) out.push({ label: 'Share with the team', onselect: () => onshare(v.id, true) });
		if (canShare && v.team && v.can_edit) out.push({ label: 'Stop sharing', onselect: () => onshare(v.id, false) });
		if (canShare && v.team && !v.starts_here) out.push({ label: 'Team starts here', onselect: () => onstart(v.id) });
		if (v.can_edit) out.push({ label: 'Delete', danger: true, onselect: () => void remove(v) });
		return out;
	}
</script>

{#snippet pick_(name: string, current: boolean, onclick: () => void, note: string = '')}
	<button type="button" class="pick" aria-current={current ? 'true' : undefined} {onclick}>
		<span class="tick" aria-hidden="true">{#if current}<Icon path={CHECK} size={16} />{/if}</span>
		<span class="pname">{name}</span>{#if note}<span class="note">· {note}</span>{/if}
	</button>
{/snippet}

<div class="switcher">
	<Popover bind:open label="Views" titled align="start" onOpenChange={(o) => o && (mode = 'list')}>
		{#snippet trigger({ props })}
			<button {...props} type="button" class="btn quiet" data-testid="view-switcher">
				<span class="vlabel">View:</span> <span class="vname">{current?.name ?? builtInName}</span>{#if changed}<span class="chg">{' (changed)'}</span>{/if}<Icon path={CHEVRON_DOWN} size={16} />
			</button>
		{/snippet}

		{#if mode === 'list'}
			<p class="group first" id="views-mine">Your views</p>
			<ul class="views" aria-labelledby="views-mine">
				<li>{@render pick_(builtInName, currentId === null, () => pick(null))}</li>
				{#each mineViews as v (v.id)}
					<li class="vrow">
						{@render pick_(v.name, currentId === v.id, () => pick(v.id))}
						{#if menuFor(v).length}<OverflowMenu label={`More for the view ${v.name}`} items={menuFor(v)} />{/if}
					</li>
				{/each}
			</ul>
			<p class="group" id="views-team">Team views</p>
			<ul class="views" aria-labelledby="views-team">
				{#each teamViews as v (v.id)}
					<li class="vrow">
						{@render pick_(v.name, currentId === v.id, () => pick(v.id), v.starts_here ? 'new people start here' : '')}
						{#if menuFor(v).length}<OverflowMenu label={`More for the view ${v.name}`} items={menuFor(v)} />{/if}
					</li>
				{/each}
			</ul>
			{#if teamViews.length === 0}
				<p class="help">{nothingSaved ? 'Save a filter you use often and it is here in one click. Team views are shared by your sales manager.' : 'Nothing is shared with the team yet.'}</p>
			{/if}
			{#if starters.length}
				<p class="group" id="views-quick">Quick views</p>
				<ul class="views" aria-labelledby="views-quick">
					{#each starters as s (s.name)}
						<li>{@render pick_(s.name, false, () => ((open = false), s.onpick()))}</li>
					{/each}
				</ul>
			{/if}
			<hr class="rule" />
			<button type="button" class="btn quiet" onclick={() => begin('new')} data-testid="view-save-as">Save as new view</button>
		{:else}
			<SaveViewForm
				rename={typeof mode === 'object'}
				name={draft}
				{canShare}
				onsubmit={submit}
				onback={() => (mode = 'list')}
			/>
		{/if}
	</Popover>

	{#if changed && actions === 'here'}
		<span class="changed">
			{#if current}<ActionButton look="main" action={{ label: 'Save', onclick: onsave, busy, reason: saveReason, testid: 'view-save' }} />{/if}
			<button type="button" class="btn quiet" onclick={ondiscard} data-testid="view-discard">Discard</button>
			<button type="button" class="btn quiet" onclick={() => ((open = true), begin('new'))}>Save as new view</button>
		</span>
	{/if}
	{#if droppedCount > 0}<p class="dropped" role="status">{droppedSentence(droppedCount)}</p>{/if}
</div>

<style>
	.switcher {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
	}
	/* A phone: View starts a row of its own and shares it with Filters, Sort and Select (UI audit,
	   23 Dec: the toolbar took four rows); it keeps its name's width, and only a long name is cut. */
	@media (max-width: 767px) {
		.switcher {
			flex: 0 1 auto;
			min-width: 0;
			max-width: 50%;
		}
		.switcher :global(.btn[data-testid='view-switcher']) {
			min-width: 0;
			max-width: 100%;
		}
		.vname {
			min-width: 0;
			overflow: hidden;
			text-overflow: ellipsis;
			white-space: nowrap;
		}
		/* The view's name alone on a phone: "View:" took the room the name needed (UI round 2, no.
		   12: "View: St…"). The button's name still says it (the label is kept for screen readers). */
		.vlabel {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip-path: inset(50%);
			white-space: nowrap;
		}
	}
	.changed {
		display: inline-flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.chg {
		color: var(--text-2);
	}
	.views {
		display: grid;
		margin: 0;
		padding: 0;
		list-style: none;
		min-width: 240px;
	}
	.vrow {
		display: flex;
		align-items: center;
	}
	.pick {
		flex: 1;
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--hit);
		padding: 0 var(--space-3);
		border: 0;
		border-radius: var(--radius-s);
		background: transparent;
		color: var(--text-strong);
		font: var(--t-body);
		text-align: start;
		cursor: pointer;
	}
	.pick:hover {
		background: var(--surface-3);
	}
	.pick[aria-current='true'] {
		font: var(--t-strong);
	}
	.tick {
		display: inline-flex;
		flex: none;
		width: 16px;
	}
	.group.first {
		margin-top: 0;
	}
	.help {
		margin: var(--space-2) 0 0;
		max-width: 260px;
		font: var(--t-label);
		color: var(--text-2);
	}
	.rule {
		margin: var(--space-3) 0;
		border: 0;
		border-top: 1px solid var(--border);
	}
	.group,
	.note {
		margin: var(--space-3) 0 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	.note {
		margin: 0;
	}
	.dropped {
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	/* "View:" says it switches saved views; it is not a filter of which rows (review 4.2). */
	.vlabel {
		color: var(--text-2);
		font-weight: 400;
	}
</style>
