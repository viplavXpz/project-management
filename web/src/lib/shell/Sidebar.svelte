<script lang="ts">
	/**
	 * The sidebar (spec Part 1), 768 px and wider: the brand and the fold button, Find, the items
	 * in their groups (one `nav` named "Main"; in Settings the settings menu, named "Settings",
	 * starting with "Back to app"), and the foot. 236 px; folded 64 px: icons, each item keeping
	 * its name (and its count's words) with the name as a tooltip on hover and focus, a count as a
	 * dot, a thin line between groups, the brand's mark without its name.
	 *
	 * It draws what it is given: the menu's rules are `items.ts`, the fold is `fold.svelte.ts`, the
	 * counts `counts.svelte.ts`; the layout (Task S3) mounts it.
	 */
	import type { Snippet } from 'svelte';
	import Brand from '$lib/ui/Brand.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import Tooltip from '$lib/ui/Tooltip.svelte';
	import { SEARCH, SIDEBAR_FOLD, SIDEBAR_OPEN } from '$lib/ui/icons';
	import type { MenuEntry } from '$lib/ui/types';
	import { countView, type NavCounts } from './counts.svelte';
	import { openFind } from './find';
	import type { NavGroup } from './items';
	import SidebarFoot from './SidebarFoot.svelte';
	import SidebarItem from './SidebarItem.svelte';

	let {
		groups,
		mode = 'main',
		brand,
		person,
		role,
		account,
		folded = false,
		onfold,
		backHref = '/',
		counts = {},
		settingsHref = '/settings',
		problems = 0,
		readOnly = false,
		setup,
		onfind = openFind
	}: {
		/** `mainGroups(...)`, or `settingsGroups(...)` in Settings. */
		groups: NavGroup[];
		mode?: 'main' | 'settings';
		/** `brandName(mainGroups(...))`: "Xperienz" or "Xperienz Sales". */
		brand: string;
		person: string;
		/** The person's role name (`/api/me`'s `role_name`, R6). */
		role: string | null;
		/** The account menu: Help (studio side), Sign out, and in a preview "Leave the preview". */
		account: MenuEntry[];
		folded?: boolean;
		/** The fold button was pressed (`fold.toggle()`). */
		onfold: () => void;
		/** Settings mode: "Back to app" (`backFromSettings(...)`). */
		backHref?: string;
		counts?: NavCounts;
		settingsHref?: string;
		/** The Admin's system problems: "Settings, 2 problems". */
		problems?: number;
		/** A preview: notices cannot be marked read. */
		readOnly?: boolean;
		/** The setup checklist's block (Task F2). */
		setup?: Snippet<[{ folded: boolean }]>;
		/** Find was pressed (Task F1 listens for `openFind`'s event). */
		onfind?: () => void;
	} = $props();

	const uid = $props.id();
	const foldName = $derived(folded ? 'Open the sidebar' : 'Fold the sidebar');
</script>

<aside class="sidebar" class:folded data-sidebar data-folded={folded}>
	<div class="head">
		<span class="brand"><Brand size={22} name={brand} showName={!folded} /></span>
		<!-- One button in both states, so the focus stays on it. -->
		<Tooltip text={foldName} side="right" delay={200} triggerProps={{ onclick: () => onfold() }}>
			{#snippet children({ props })}
				<button {...props} type="button" class="btn icon fold" aria-label={foldName} data-testid="sidebar-fold">
					<Icon path={folded ? SIDEBAR_OPEN : SIDEBAR_FOLD} />
				</button>
			{/snippet}
		</Tooltip>
	</div>

	<Tooltip text="Find" side="right" delay={200} disabled={!folded} triggerProps={{ onclick: () => onfind() }}>
		{#snippet children({ props })}
			<!-- Its name is its visible word, "Find" (the "Ctrl K" hint is left out of the name and given
			     as its shortcut instead); folded, with no word drawn, the name is the label. -->
			<button {...props} type="button" class="find" class:folded aria-label={folded ? 'Find' : undefined} aria-keyshortcuts="Control+K" data-testid="sidebar-find">
				<Icon path={SEARCH} size={18} />
				{#if !folded}<span class="find-word">Find</span><kbd aria-hidden="true">Ctrl K</kbd>{/if}
			</button>
		{/snippet}
	</Tooltip>

	<nav class="menu" aria-label={mode === 'settings' ? 'Settings' : 'Main'}>
		{#if mode === 'settings'}
			<div class="back">
				<SidebarItem item={{ label: 'Back to app', href: backHref, icon: 'arrow-left', current: false }} {folded} />
			</div>
		{/if}
		{#each groups as g, i (i)}
			{#if folded && i > 0}<div class="sep" aria-hidden="true"></div>{/if}
			{#if g.heading}
				<p class="grp" class:sr-only={folded} id="{uid}-g{i}">{g.heading}</p>
			{/if}
			<ul aria-labelledby={g.heading ? `${uid}-g${i}` : undefined}>
				{#each g.items as item (item.id)}
					<li><SidebarItem {item} view={countView(item.count, counts)} {folded} /></li>
				{/each}
			</ul>
		{/each}
	</nav>

	<SidebarFoot {folded} {setup} {settingsHref} {problems} {person} {role} {account} {readOnly} />
</aside>

<style>
	.sidebar {
		/* Beside the page, the window's full height; under the preview banner when there is one. */
		position: sticky;
		top: var(--banner);
		flex: none;
		align-self: flex-start;
		z-index: var(--z-sticky);
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		width: var(--side);
		height: calc(100vh - var(--banner));
		height: calc(100dvh - var(--banner));
		padding: var(--space-3) 10px;
		overflow-x: hidden;
		overflow-y: auto;
		background: var(--surface-1);
		border-right: 1px solid var(--border);
		scrollbar-width: thin;
	}
	.sidebar.folded {
		width: var(--side-folded);
	}
	@media (prefers-reduced-motion: no-preference) {
		.sidebar {
			transition: width var(--fast);
		}
	}
	.head {
		display: flex;
		align-items: center;
		gap: 10px;
		padding: 0 0 6px 8px;
		color: var(--text-strong);
		font: var(--t-strong);
	}
	.folded .head {
		flex-direction: column;
		gap: var(--space-1);
		padding: 0 0 6px;
	}
	.brand {
		display: inline-flex;
		min-width: 0;
		white-space: nowrap;
	}
	.fold {
		margin-left: auto;
		width: 36px;
		min-height: 36px;
	}
	.folded .fold {
		margin: 0;
	}
	.find {
		display: flex;
		align-items: center;
		gap: 10px;
		width: 100%;
		min-height: 36px;
		padding: 0 10px;
		background: var(--surface-2);
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		color: var(--text-2);
		font: var(--t-body);
		text-align: left;
		cursor: pointer;
	}
	.find:hover {
		color: var(--text-strong);
		background: var(--surface-3);
	}
	.find.folded {
		justify-content: center;
		padding: 0;
	}
	.find-word {
		flex: 1;
	}
	kbd {
		padding: 0 5px;
		border: 1px solid var(--border);
		border-radius: var(--radius-s);
		color: var(--text-2);
		font: var(--t-tiny);
	}
	/* The menu scrolls between the head and the foot, so the foot (the phone, Settings, the
	   account) stays in view; on a short window the whole sidebar scrolls instead. */
	.menu {
		display: flex;
		flex-direction: column;
		flex: 1 1 auto;
		min-height: 0;
		overflow-y: auto;
		scrollbar-width: thin;
	}
	@media (max-height: 599px) {
		.menu {
			flex: none;
			overflow: visible;
		}
	}
	.back {
		margin-bottom: var(--space-2);
	}
	.grp {
		margin: 0;
		padding: 14px 10px var(--space-1);
		color: var(--text-2);
		font: var(--t-tiny);
	}
	.menu > .grp:first-child,
	.back + .grp {
		padding-top: 6px;
	}
	ul {
		display: flex;
		flex-direction: column;
		gap: 2px;
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.sep {
		height: 1px;
		margin: var(--space-2) var(--space-3);
		background: var(--border);
	}
	@media (pointer: coarse) {
		.fold {
			width: var(--hit);
			min-height: var(--hit);
		}
		.find {
			min-height: var(--hit);
		}
	}
</style>
