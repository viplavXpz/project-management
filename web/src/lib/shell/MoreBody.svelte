<script lang="ts">
	/**
	 * What the More sheet holds (ruling R28; ruling 8, review 1): a small X at the top right; in
	 * Settings "Back to app" (as the sidebar); then, in a scrolling middle, the groups of the menu
	 * WITHOUT what the bottom bar already shows (`bar`: its hrefs), and a status block (the phone's
	 * state when calling is on, the setup checklist's block), drawn as a box so it is not taken
	 * for a link. The middle fades at a cut edge and says "More below". The foot is pinned and
	 * always in view: Ask (the helper on), Settings (current while in Settings) beside Help, then
	 * the person with Sign out and, in a preview, "Leave the preview". `MoreSheet` is the dialog.
	 */
	import type { Snippet } from 'svelte';
	import AskButton from '$lib/assistant/AskButton.svelte';
	import { assistant } from '$lib/assistant/instance';
	import PhonePill from '$lib/sales/calls/PhonePill.svelte';
	import { phone } from '$lib/sales/calls/phone.svelte';
	import { rowLabel } from '$lib/sales/calls/pill';
	import Icon from '$lib/ui/Icon.svelte';
	import { CHEVRON_DOWN, CLOSE } from '$lib/ui/icons';
	import { scrollHintY } from '$lib/ui/scroll-hint';
	import type { MenuEntry } from '$lib/ui/types';
	import { countView, type NavCounts } from './counts.svelte';
	import type { NavGroup } from './items';
	import SidebarItem from './SidebarItem.svelte';
	import { settingsLabel } from './words';

	let {
		groups,
		settings,
		account,
		person,
		role,
		counts = {},
		problems = 0,
		mode = 'main',
		backHref = '/',
		bar = [],
		setup,
		onclose
	}: {
		groups: NavGroup[];
		settings: string;
		account: MenuEntry[];
		person: string;
		role: string | null;
		counts?: NavCounts;
		problems?: number;
		/** In Settings the groups are the settings menu: "Back to app" first, Settings current. */
		mode?: 'main' | 'settings';
		/** Settings mode: "Back to app" (`backFromSettings(...)`). */
		backHref?: string;
		/** The addresses the bottom bar already shows: not repeated here (the sheet starts with
		 *  what is NOT on the bar). Empty in Settings, whose menu is not on the bar. */
		bar?: string[];
		/** The setup checklist's block (Task F2; R42); `onclose` closes the sheet when it is followed. */
		setup?: Snippet<[{ onclose: () => void }]>;
		/** A link was followed, an action chosen, or Close pressed. */
		onclose: () => void;
	} = $props();

	const uid = $props.id();
	// The rows draw themselves only when they apply; the block goes with them.
	const calling = $derived(phone.state.calling && rowLabel(phone.state.dock, phone.state.onCall) !== '');
	const settingsView = $derived(settingsLabel(problems).view);
	type Item = Extract<MenuEntry, { type?: 'item' }>;
	const entries = $derived(account.filter((e): e is Item => !e.type || e.type === 'item'));
	// Links (Help) stand beside Settings; actions (Sign out, Leave the preview) beside the person.
	const links = $derived(entries.filter((e) => e.href));
	const actions = $derived(entries.filter((e) => !e.href));
	const onBar = $derived(new Set(bar));
	const shown = $derived(
		groups
			.map((g) => ({ ...g, items: g.items.filter((i) => !onBar.has(i.href)) }))
			.filter((g) => g.items.length > 0)
	);
</script>

<div class="sheet" data-testid="more-sheet">
	<!-- Top right, on the title's line; the first control, so the sheet opens with the focus on it. -->
	<button type="button" class="btn icon close" onclick={onclose} aria-label="Close" data-testid="more-close">
		<Icon path={CLOSE} size={20} />
	</button>
	{#if mode === 'settings'}
		<div class="back">
			<SidebarItem item={{ label: 'Back to app', href: backHref, icon: 'arrow-left', current: false }} onclick={onclose} />
		</div>
	{/if}
	<div class="scroll-wrap">
		<div class="scroll" use:scrollHintY data-testid="more-scroll">
			{#each shown as g, i (i)}
				<section aria-labelledby={g.heading ? `${uid}-g${i}` : undefined}>
					{#if g.heading}<p class="grp" id="{uid}-g{i}" data-keep-with-next>{g.heading}</p>{/if}
					<ul>
						{#each g.items as item (item.id)}
							<li><SidebarItem {item} view={countView(item.count, counts, problems)} onclick={onclose} /></li>
						{/each}
					</ul>
				</section>
			{/each}
			{#if calling || setup}
				<!-- Status, not destinations: a box of its own, so it does not look like the links above. -->
				<div class="status" role="group" aria-label="Status" data-testid="more-status">
					<PhonePill row side="bottom" />
					{#if setup}{@render setup({ onclose })}{/if}
				</div>
			{/if}
		</div>
		<span class="cue" aria-hidden="true" data-testid="more-cue"><Icon path={CHEVRON_DOWN} size={14} />More below</span>
	</div>
	<div class="pinned" data-testid="more-foot">
		{#if assistant.available}
			<!-- The sheet closes first: the helper's panel then takes the focus. -->
			<AskButton row onbeforeopen={onclose} />
		{/if}
		<div class="pair">
			<SidebarItem item={{ label: 'Settings', href: settings, icon: 'settings', current: mode === 'settings' }} currentAs="true" view={settingsView} onclick={onclose} />
			{#each links as e (e.label)}
				<a class="ui-navrow" href={e.href} onclick={onclose}>{e.label}</a>
			{/each}
		</div>
		<div class="who">
			<p class="name">{person}{#if role}<small>{role}</small>{/if}</p>
			<ul class="actions">
				{#each actions as e (e.label)}
					<li>
						<button
							type="button"
							class="ui-navrow"
							disabled={e.disabled}
							onclick={() => {
								onclose();
								e.onselect?.();
							}}>{e.label}</button
						>
					</li>
				{/each}
			</ul>
		</div>
	</div>
</div>

<style>
	/* The sheet fills the dialog's height: the middle scrolls, the foot stays at the bottom. */
	.sheet {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		flex: 1 1 auto;
		min-height: 0;
	}
	.scroll-wrap {
		position: relative;
		display: flex;
		flex-direction: column;
		flex: 1 1 auto;
		min-height: 0;
	}
	.scroll {
		flex: 1 1 auto;
		min-height: 0;
		overflow-y: auto;
		overscroll-behavior: contain;
		scroll-padding-block: 44px;
	}
	/* More past an edge: the rows fade out there, and a pill says so in words. */
	.scroll:global([data-more-bottom]) {
		mask-image: linear-gradient(to bottom, #000 calc(100% - 36px), transparent);
	}
	.scroll:global([data-more-top]) {
		mask-image: linear-gradient(to top, #000 calc(100% - 36px), transparent);
	}
	.scroll:global([data-more-top][data-more-bottom]) {
		mask-image: linear-gradient(to bottom, transparent, #000 36px, #000 calc(100% - 36px), transparent);
	}
	.cue {
		position: absolute;
		bottom: 4px;
		left: 50%;
		display: none;
		align-items: center;
		gap: 4px;
		padding: 3px 12px;
		transform: translateX(-50%);
		border: 1px solid var(--border);
		border-radius: var(--radius-round);
		background: var(--surface-3);
		color: var(--text-strong);
		font: var(--t-tiny);
		pointer-events: none;
	}
	.scroll:global([data-more-bottom]) ~ .cue {
		display: inline-flex;
	}
	.grp:global([data-orphan]) {
		visibility: hidden;
	}
	.grp {
		margin: 0;
		padding: var(--space-3) 10px var(--space-1);
		color: var(--text-2);
		font: var(--t-label);
	}
	ul {
		display: flex;
		flex-direction: column;
		gap: 2px;
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.sheet :global(.ui-navrow) {
		min-height: var(--hit);
	}
	.status {
		display: flex;
		flex-direction: column;
		gap: 2px;
		margin-top: var(--space-4);
		padding: var(--space-1);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-2);
	}
	/* The foot: always in view. */
	.pinned {
		flex: none;
		display: flex;
		flex-direction: column;
		gap: 2px;
		margin-top: var(--space-2);
		padding-top: var(--space-2);
		border-top: 1px solid var(--border);
	}
	.pair {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 2px;
	}
	/* Settings' number stands right after its word, never at the edge beside Help (review 5.6). */
	.pair :global(.ui-navrow__label) {
		flex: 0 1 auto;
	}
	.pair :global(.ui-navrow__chip) {
		margin-left: var(--space-1);
	}
	.who {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		margin-top: var(--space-1);
	}
	.name {
		display: grid;
		min-width: 0;
		margin: 0;
		padding: var(--space-1) 10px;
		color: var(--text-strong);
		font: var(--t-strong);
	}
	.actions {
		flex-direction: row;
		flex: none;
	}
	small {
		color: var(--text-2);
		font: var(--t-tiny);
	}
	/* A small X on the title's line, at the sheet's top right (the dialog box is its containing block). */
	.close {
		position: absolute;
		top: var(--space-2);
		right: var(--space-2);
	}
	.back {
		margin-bottom: var(--space-1);
	}
</style>
