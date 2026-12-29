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
	import { CHEVRON_DOWN, CHEVRON_RIGHT, CHEVRON_UP, SEARCH, SIDEBAR_FOLD, SIDEBAR_OPEN } from '$lib/ui/icons';
	import { scrollHintY } from '$lib/ui/scroll-hint';
	import type { MenuEntry } from '$lib/ui/types';
	import { countView, type NavCounts } from './counts.svelte';
	import { openFind } from './find';
	import SidebarPills from '$lib/sales/day/SidebarPills.svelte';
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

	// Review 3.2: in Settings each group folds, so the menu fits a 1366x768 laptop. The open page's
	// group is always open; another opens when its heading is pressed, and stays as the person left
	// it (this browser). Folded to the rail, every icon shows.
	const GROUPS_KEY = 'xp.settings.groups';
	function readGroups(): Record<string, boolean> {
		try {
			return JSON.parse(localStorage.getItem(GROUPS_KEY) ?? '{}') as Record<string, boolean>;
		} catch {
			return {};
		}
	}
	let chosen = $state<Record<string, boolean>>({});
	// Read after hydration, so the server's page and the browser's first draw agree.
	$effect(() => {
		chosen = readGroups();
	});
	const folds = $derived(mode === 'settings' && !folded);
	function isOpen(g: NavGroup): boolean {
		if (!folds || !g.heading || g.items.some((i) => i.current)) return true;
		return chosen[g.heading] ?? false;
	}
	function toggleGroup(g: NavGroup) {
		chosen = { ...chosen, [g.heading]: !isOpen(g) };
		try {
			localStorage.setItem(GROUPS_KEY, JSON.stringify(chosen));
		} catch {
			// Not kept: it stays this way on this page.
		}
	}
	/** A folded group still says that something inside it has a number. */
	const marked = (g: NavGroup) => g.items.some((i) => countView(i.count, counts, problems) !== null);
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
			<button {...props} type="button" class="find" class:folded title={folded ? undefined : 'Find (Ctrl K)'} aria-label={folded ? 'Find' : undefined} aria-keyshortcuts="Control+K" aria-haspopup="dialog" data-testid="sidebar-find">
				<Icon path={SEARCH} size={18} />
				{#if !folded}<span class="find-word">Find</span><kbd aria-hidden="true">Ctrl K</kbd>{/if}
			</button>
		{/snippet}
	</Tooltip>

	<!-- The menu scrolls between the head and the foot: a fade at an edge with more past it, a dot
	     there when an item with a count is past it, the open item kept in view, a group's heading
	     never shown without its first item (`scrollHintY`). -->
	<div class="menu-wrap">
		<nav class="menu" aria-label={mode === 'settings' ? 'Settings' : 'Main'} use:scrollHintY data-testid="sidebar-menu">
			{#if mode === 'settings'}
				<div class="back">
					<SidebarItem item={{ label: 'Back to app', href: backHref, icon: 'arrow-left', current: false }} {folded} />
				</div>
			{/if}
			{#each groups as g, i (i)}
				{#if folded && i > 0}<div class="sep" class:area={!!g.area && g.area !== groups[i - 1]?.area} aria-hidden="true"></div>{/if}
				{#if g.heading && folds && !g.items.some((it) => it.current)}
					{@const open = isOpen(g)}
					<div class="grp-h" data-keep-with-next>
						<button type="button" class="grp grp-btn" id="{uid}-g{i}" aria-expanded={open} aria-controls="{uid}-l{i}" onclick={() => toggleGroup(g)} data-testid="settings-group-toggle">
							<Icon path={open ? CHEVRON_DOWN : CHEVRON_RIGHT} size={14} />{g.heading}{#if !open && marked(g)}<span class="grp-dot" aria-hidden="true"></span><span class="sr-only">, something waits inside</span>{/if}
						</button>
					</div>
				{:else if g.heading}
					<p class="grp" class:sr-only={folded} class:area={i > 0 && !!g.area && g.area !== groups[i - 1]?.area} id="{uid}-g{i}" data-keep-with-next>{g.heading}</p>
				{/if}
				<ul id="{uid}-l{i}" aria-labelledby={g.heading ? `${uid}-g${i}` : undefined} hidden={!isOpen(g)}>
					{#each g.items as item (item.id)}
						<li><SidebarItem {item} view={countView(item.count, counts, problems)} {folded} /></li>
					{/each}
				</ul>
			{/each}
		</nav>
		<!-- The cue (ruling 8): the fade says "more", these say it in words. "More below" shows whenever the
		     menu is cut at its foot (a dot in it when an item with a mark is out of view); the arrow at
		     the top only when an item with a mark is above. Folded, the arrow alone. -->
		<span class="marked up" aria-hidden="true" data-testid="sidebar-marked-above"><Icon path={CHEVRON_UP} size={14} /></span>
		<span class="marked down" aria-hidden="true" data-testid="sidebar-marked-below"><Icon path={CHEVRON_DOWN} size={14} />{#if !folded}<span class="cue-word">More below</span>{/if}</span>
	</div>

	{#if mode === 'main'}<SidebarPills {folded} />{/if}

	<SidebarFoot {folded} {setup} {settingsHref} {problems} {person} {role} {account} {readOnly} current={mode === 'settings'} />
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
	/* The key hint needs a wide window; the button's title keeps it. */
	@media (max-width: 1439.98px) {
		kbd {
			display: none;
		}
	}
	/* The menu scrolls between the head and the foot, so the foot (the phone, Settings, the
	   account) stays in view; on a short window the whole sidebar scrolls instead. */
	.menu-wrap {
		position: relative;
		display: flex;
		flex-direction: column;
		flex: 1 1 auto;
		min-height: 0;
	}
	.menu {
		display: flex;
		flex-direction: column;
		flex: 1 1 auto;
		min-height: 0;
		overflow-y: auto;
		scrollbar-width: thin;
		/* A row reached by Tab stops clear of the fades (`FADE`, 36 px deep). */
		scroll-padding-block: 44px;
	}
	/* More past an edge: the items fade out there. */
	.menu[data-more-bottom] {
		mask-image: linear-gradient(to bottom, #000 calc(100% - 36px), transparent);
	}
	.menu[data-more-top] {
		mask-image: linear-gradient(to top, #000 calc(100% - 36px), transparent);
	}
	.menu[data-more-top][data-more-bottom] {
		mask-image: linear-gradient(to bottom, transparent, #000 36px, #000 calc(100% - 36px), transparent);
	}
	/* More past an edge, said out loud: a small pill on a line of its own, above or below the menu,
	   so it never covers an item. A dot in it says an item with a mark (a number) is out of view
	   that way. */
	.marked {
		display: none;
		flex: none;
		align-self: center;
		align-items: center;
		gap: 4px;
		margin-block: 2px;
		padding: 2px 10px;
		border: 1px solid var(--border);
		border-radius: var(--radius-round);
		background: var(--surface-3);
		color: var(--text-strong);
		font: var(--t-tiny);
		white-space: nowrap;
		pointer-events: none;
	}
	.marked.up {
		order: -1;
	}
	.menu[data-marked-below] ~ .marked.down::after,
	.menu[data-marked-above] ~ .marked.up::after {
		content: '';
		width: 6px;
		height: 6px;
		border-radius: 50%;
		background: var(--text-strong);
	}
	.menu[data-marked-above] ~ .marked.up,
	.menu[data-more-bottom] ~ .marked.down {
		display: inline-flex;
	}
	@media (max-height: 599px) {
		.menu-wrap,
		.menu {
			flex: none;
			overflow: visible;
		}
	}
	/* The heading's first item is cut off below it: the heading waits for it. */
	.grp[data-orphan] {
		visibility: hidden;
	}
	/* Tighter than the More sheet's rows (a pointer, not a thumb), so the Admin's whole main menu
	   fits a 1366x768 laptop with the setup block hidden; with it, the fade (the foot's rows are as
	   tight, SidebarFoot). */
	.menu :global(.ui-navrow) {
		min-height: 34px;
		padding-block: 5px;
	}
	.back {
		margin-bottom: var(--space-2);
	}
	/* Group names: 13 px (was 12) and the body's grey, so they read on the dark ground; a line
	   above each group after the first marks where work ends and the sales group starts. */
	.grp {
		margin: 0;
		padding: 10px 10px var(--space-1);
		color: var(--text);
		font: var(--t-label);
	}
	.menu > ul + .grp,
	.menu > ul + .grp-h {
		margin-top: var(--space-2);
		padding-top: var(--space-3);
		border-top: 1px solid var(--border);
	}
	/* Where studio work ends and sales starts (review 5.6): a stronger line, more room. */
	.menu > ul + .grp.area {
		margin-top: var(--space-3);
		border-top: 1px solid var(--control-line);
	}
	.sep.area {
		background: var(--control-line);
	}
	/* A Settings group's heading is its fold button (review 3.2). */
	.grp-h {
		margin: 0;
		font: inherit;
	}
	.grp-btn {
		display: flex;
		align-items: center;
		gap: 6px;
		width: 100%;
		min-height: var(--hit-s);
		padding: 4px 10px;
		border: 0;
		border-radius: var(--radius-input);
		background: none;
		text-align: left;
		cursor: pointer;
	}
	.grp-btn:hover {
		background: var(--surface-2);
		color: var(--text-strong);
	}
	.grp-dot {
		width: 6px;
		height: 6px;
		margin-left: auto;
		border-radius: 50%;
		background: var(--text-strong);
	}
	ul[hidden] {
		display: none;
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
	/* Short windows (small laptops, 29 Dec): tighter rows, headings and foot rows, so the whole
	   menu of someone with every item fits 720 px with both sales pills. Buttons keep 36 px. */
	@media (min-width: 768px) and (max-height: 800px) and (pointer: fine) {
		.sidebar {
			padding-block: var(--space-2);
		}
		.head {
			padding-bottom: 0;
		}
		.menu :global(.ui-navrow),
		.sidebar :global(.foot .ui-navrow) {
			min-height: var(--hit-s);
			padding-block: 3px;
		}
		.menu ul {
			gap: 0;
		}
		.grp,
		.menu > .grp:first-child,
		.back + .grp {
			padding-block: 2px;
		}
		.menu > ul + .grp,
		.menu > ul + .grp-h {
			margin-top: var(--space-1);
			padding-top: var(--space-1);
		}
		.menu > ul + .grp.area {
			margin-top: 6px;
		}
		.back {
			margin-bottom: var(--space-1);
		}
		.sep {
			margin-block: var(--space-1);
		}
	}
	/* The rail on the shortest of those: the brand's mark gives its line to the menu. */
	@media (min-width: 768px) and (max-height: 740px) {
		.folded .brand {
			display: none;
		}
	}
	/* The rail where every icon fits (no scrollbar taking width): the row is wider, so the count
	   sits beside the icon's corner and needs no strip of its own above it. */
	@media (min-width: 768px) and (min-height: 700px) and (max-height: 800px) and (pointer: fine) {
		.sidebar.folded {
			padding-inline: var(--space-1);
		}
		.sidebar.folded .menu :global(.ui-navrow[data-marked]) {
			padding-block: 3px;
		}
		.sidebar.folded .menu :global(.rail-count) {
			padding-inline: 2px;
		}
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
