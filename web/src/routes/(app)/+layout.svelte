<script lang="ts">
	/**
	 * The signed-in layout (UI redesign Part 1). The studio side gets the sidebar shell
	 * (`html[data-shell="sidebar"]`): the sidebar beside `main#main` from 768 px, the top strip,
	 * the bottom bar and More under it. A client, and a page that returns `topBar` from its load
	 * (the review room), keep today's top bar (`html[data-shell="top"]`).
	 *
	 * Only one of the sidebar and the phone's pieces is in the page (their controls share test
	 * ids and names). The server cannot know the width, so it draws both and CSS shows the one that
	 * fits; in the browser the width is known before hydration, and the other is dropped then.
	 */
	import { afterNavigate, beforeNavigate, goto, invalidateAll } from '$app/navigation';
	import { toast } from '$lib/ui/toast.svelte';
	import { browser } from '$app/env';
	import { onMount, untrack } from 'svelte';
	import { api, sendJson } from '$lib/api/client';
	import { clearDrafts } from '$lib/review/draft-store';
	import { watchQc } from '$lib/review/qc-watch';
	import PreviewBanner from '$lib/components/PreviewBanner.svelte';
	// Plan 7 (S6): live updates and the offline line.
	import LiveInvalidator from '$lib/live/LiveInvalidator.svelte';
	import LiveStatus from '$lib/live/LiveStatus.svelte';
	// Plan 7 (S5): the bell, the first-sign-in WhatsApp notice and the time zone.
	import NoticeBell from '$lib/notify/NoticeBell.svelte';
	import WhatsAppNotice from '$lib/notify/WhatsAppNotice.svelte';
	import { firstSignInNoticeDue } from '$lib/notify/prefs';
	import { detectTimeZone, shouldSendTimeZone } from '$lib/notify/timezone';
	import type { NotifySettings } from '$lib/notify/types';
	import { setReactiveZone } from '$lib/zone.svelte';
	import TopBar from '$lib/ui/TopBar.svelte';
	import type { MenuEntry } from '$lib/ui/types';
	import { onLive } from '$lib/live/connection.svelte';
	import { landing, usesSales } from '$lib/nav';
	// Sales CRM: the phone, the call card, call-back reminders and the wrap-up stay on every page
	// for people in sales (design §8.1, §7.3); they render nothing for anyone else.
	import PhoneDock from '$lib/sales/calls/PhoneDock.svelte';
	import PhonePill from '$lib/sales/calls/PhonePill.svelte';
	import Reminders from '$lib/sales/day/Reminders.svelte';
	import NeedsEmailCard from '$lib/sales/day/NeedsEmailCard.svelte';
	import WrapUpHost from '$lib/sales/people/WrapUpHost.svelte';
	// R16: the Inbox's toast, tab title and browser notification, on every page.
	import InboxWatch from '$lib/sales/whatsapp/InboxWatch.svelte';
	import type { WorkView } from '$lib/work/types';
	import { adminAccess } from '$lib/admin/access';
	import { healthDot, refreshHealthDot } from '$lib/admin/health-dot.svelte';
	import { page } from '$app/state';
	import { listAddress } from '$lib/ui/table/address';
	import Loading from '$lib/client/Loading.svelte';
	import NavProgress from '$lib/ui/NavProgress.svelte';
	import { trackBack } from '$lib/ui/back-history.svelte';
	// AI helper: the Ask button (lane 2) and the walk-through overlay (lane 1).
	import AskButton from '$lib/assistant/AskButton.svelte';
	import AskPanel from '$lib/assistant/Panel.svelte';
	import { assistant } from '$lib/assistant/instance';
	import GuideOverlay from '$lib/guides/Overlay.svelte';
	import { guides } from '$lib/guides/run.svelte';
	// The shell (Part 1): the menu's rules, its pieces, the fold, the counts, the way back.
	import { backFromSettings, barItems, brandName, inSettings, mainGroups, menuPath, settingsGroups, settingsPlace } from '$lib/shell/items';
	import Sidebar from '$lib/shell/Sidebar.svelte';
	import TopStrip from '$lib/shell/TopStrip.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { CHEVRON_LEFT } from '$lib/ui/icons';
	import BottomBar from '$lib/shell/BottomBar.svelte';
	import MoreSheet from '$lib/shell/MoreSheet.svelte';
	import Find from '$lib/shell/Find.svelte';
	import { callingLayout, fold } from '$lib/shell/fold.svelte';
	import { leadBar } from '$lib/shell/lead-bar.svelte';
	import { counts, countLabel, moreMark } from '$lib/shell/counts.svelte';
	import { lastOutside } from '$lib/shell/last-outside.svelte';
	import { shownMe } from '$lib/shell/shown-me.svelte';
	import { settingsLabel } from '$lib/shell/words';
	// The setup checklist's block (Part 3, Task F2): the sidebar's foot, More on a phone (R42).
	import SetupBlock from '$lib/shell/SetupBlock.svelte';
	import { block as setupBlockOf, mayOpenSetup } from '$lib/setup/setup';
	import { setup } from '$lib/setup/store.svelte';

	let { data, children } = $props();

	// The page before this one, for the "← Back" link of detail pages.
	trackBack();
	// Who is shown, for the root error page: a failed move inside the app keeps this menu (UI audit 24 Dec, no. 25).
	$effect.pre(() => shownMe.note(data.me));

	const preview = $derived(!!data.me.preview_of);
	// A client's person, and the review room for everyone: today's top bar (spec "Who keeps
	// today's top bar"). An error page keeps the sidebar (its load returns no `topBar`).
	const topShell = $derived(data.me.side !== 'studio' || !!page.data.topBar);

	/** The phone layout is under 768 px (spec Part 1). Known in the browser before hydration, so
	 *  the piece that does not fit is never mounted there; null on the server: both are drawn. */
	const WIDE = '(min-width: 768px)';
	let wide = $state<boolean | null>(browser ? matchMedia(WIDE).matches : null);
	onMount(() => {
		const mq = matchMedia(WIDE);
		const changed = () => (wide = mq.matches);
		changed();
		mq.addEventListener('change', changed);
		return () => mq.removeEventListener('change', changed);
	});

	// The fold (spec Part 1): by the window's width, beside an open side panel (R8:
	// `html[data-side-panel]`, set by SidePanel), and while the calling layout's queue column is
	// open (`callingLayout`, set by the page that shows it; the widths are `foldsByItself`'s).
	function sidePanelOpen(): boolean {
		return browser && document.documentElement.hasAttribute('data-side-panel');
	}
	let innerWidth = $state(browser ? window.innerWidth : 0);
	let panelOpen = $state(sidePanelOpen());
	// Before hydration, so a window that folds it never draws it open first.
	// The lead page's queue is a bar across the top since 16 Dec (the menu keeps its words), so a
	// lead opened from Today no longer folds the sidebar by itself.
	if (browser) {
		fold.watch(window.innerWidth, { panelOpen: sidePanelOpen(), calling: callingLayout.open });
	}
	$effect(() => {
		const reasons = { panelOpen, calling: callingLayout.open };
		const w = innerWidth;
		untrack(() => fold.watch(w, reasons));
	});
	onMount(() => {
		const seen = new MutationObserver(() => (panelOpen = sidePanelOpen()));
		seen.observe(document.documentElement, { attributes: true, attributeFilter: ['data-side-panel'] });
		return () => seen.disconnect();
	});

	// Which shell, on the page itself (`html[data-shell]`): what sticks reads `--top` from it.
	$effect(() => {
		document.documentElement.dataset.shell = topShell ? 'top' : 'sidebar';
	});
	onMount(() => () => {
		delete document.documentElement.dataset.shell;
	});

	// The page area (spec "Floating and fixed pieces"): `--page-left` follows the sidebar's fold
	// (`html[data-sidebar]`, tokens.css), `--page-width` the page area's width (the column), so toasts and
	// dialogs centre on the page and the loading bar starts at its edge.
	$effect(() => {
		document.documentElement.dataset.sidebar = fold.folded ? 'folded' : 'open';
	});
	let mainEl = $state<HTMLElement>();
	$effect(() => {
		const el = mainEl;
		const root = document.documentElement;
		if (!el || topShell) return;
		// The page area is the column beside the sidebar, not `main`: a page narrower than the area
		// is centred in it (margin auto), so its own width is not where the toast or dialog centres.
		const area = el.parentElement ?? el;
		const write = () => root.style.setProperty('--page-width', `${area.getBoundingClientRect().width}px`);
		const sizes = new ResizeObserver(write);
		sizes.observe(area);
		write();
		return () => {
			sizes.disconnect();
			root.style.removeProperty('--page-width');
		};
	});
	onMount(() => () => {
		delete document.documentElement.dataset.sidebar;
	});

	// The preview banner stays at the top of the window: what sticks under it (the sidebar, the
	// strip, `--top`) moves down by its height.
	let bannerHeight = $state(0);
	$effect(() => {
		const root = document.documentElement;
		if (preview && bannerHeight > 0) root.style.setProperty('--banner', `${bannerHeight}px`);
		else root.style.removeProperty('--banner');
	});
	onMount(() => () => document.documentElement.style.removeProperty('--banner'));

	const access = $derived(adminAccess(data.me.studio_caps));
	// Admins only: how many things are wrong, from the system report that Health reads too.
	const problems = $derived(access.system && !preview ? (healthDot.count ?? 0) : 0);
	onMount(() => {
		if (!access.system || data.me.preview_of) return;
		void refreshHealthDot();
		const timer = setInterval(() => void refreshHealthDot(), 5 * 60_000);
		return () => clearInterval(timer);
	});

	// The menu's counts, for the sidebar shell only (nothing draws them under the top bar): read
	// once, then on the live hints (a preview reads once, R15). Back from the review room, again.
	const drawsCounts = $derived(!topShell);
	$effect(() => {
		if (!drawsCounts) return;
		return untrack(() => counts.start({ preview: !!data.me.preview_of }));
	});

	// A page that reloads its own data (after an action, or on its own hint) may have changed a
	// count the live hints have not reached yet: read them again soon (not in a preview, R15).
	let shownData: unknown = null;
	$effect(() => {
		const d = page.data;
		untrack(() => {
			if (shownData !== null && shownData !== d && drawsCounts && !data.me.preview_of) counts.soon();
			shownData = d;
		});
	});

	// Review 5.5: with no connection, moving to another page would fail and draw the bare error page
	// without the menu. The page stays, a line says why, and the move happens once the connection is
	// back (the offline line under the menu says so too).
	let waitingFor: URL | null = null;
	beforeNavigate((nav) => {
		if (!browser || navigator.onLine || nav.willUnload || nav.shallow || !nav.to) return;
		nav.cancel();
		waitingFor = nav.to.url;
		toast("You're offline. The page opens when you're back online.", 'warning');
	});
	onMount(() => {
		const online = () => {
			const to = waitingFor;
			waitingFor = null;
			if (to) void goto(to);
		};
		window.addEventListener('online', online);
		return () => window.removeEventListener('online', online);
	});

	// "Back to app" from Settings: the last page outside it, in this tab.
	afterNavigate(() => lastOutside.note(listAddress()));

	// The setup checklist (studio side only: a client's is Not found): read once per page load,
	// and again after the person leaves a Settings page, where every item is fixed (`rereadAfter`;
	// coming back from Google is a page load). A preview reads once (R15) and ignores the hide mark.
	onMount(() => {
		if (data.me.side !== 'studio') return;
		return setup.start({ person: data.me.user_id, preview: !!data.me.preview_of });
	});
	afterNavigate(({ from, to }) => {
		if (to) setup.moved(from?.url.pathname ?? null, to.url.pathname);
	});
	// R43: an Admin (settings.manage) sees it while anything is open; anyone else while something
	// they can fix themselves is (a link to a page of their own Settings menu, I1).
	const setupViewer = $derived({
		page: mayOpenSetup(data.me),
		admin: data.me.side === 'studio' && data.me.studio_caps.includes('settings.manage'),
		reachable: settingsPlace(data.me)
	});
	const setupBlock = $derived(setup.items ? setupBlockOf(setup.items, setup.hidden, setupViewer) : null);

	// The Ask button shows only when the API says the helper is available to this person: asked
	// once per page load (and again when an admin changes the switch). What this tab said to the
	// helper is forgotten when the layout goes (sign-out, or the session ended).
	onMount(() => {
		void assistant.refreshStatus();
		return () => assistant.clear();
	});

	// A Lead Artist sees My work in the menu only with work of their own: asked once, and again on a hint.
	let hasWork = $state(false);
	async function askForWork() {
		if (landing(data.me) !== 'home') return;
		try {
			const res = await api(fetch, '/api/me/work');
			if (res.ok) hasWork = ((await res.json()) as WorkView).groups.some((g) => g.items.length > 0 || g.fixes.length > 0);
		} catch {
			// Offline: the menu stays as it is.
		}
	}
	onMount(() => {
		void askForWork();
		return onLive(['work'], () => void askForWork());
	});

	const path = $derived(page.url.pathname);
	// R45: a lead in the calling layout is under Today in the menu and the bottom bar.
	const groups = $derived(mainGroups(data.me, menuPath(page.url), hasWork));
	const brand = $derived(brandName(groups));
	// Settings is a view of its own; an error page there keeps the main menu, a way out.
	const settingsMode = $derived(inSettings(path) && !page.error);
	const settingsMenu = $derived(settingsGroups(data.me, path));
	const menu = $derived(settingsMode ? settingsMenu : groups);
	const backHref = $derived(backFromSettings(lastOutside.value, data.me));
	// The foot's Settings opens the first settings page the person may see; the Admin with
	// problems goes to Health (today's account menu did the same).
	const settingsHref = $derived(
		access.health && problems > 0 ? '/settings/health' : (settingsMenu[0]?.items[0]?.href ?? '/settings/notifications')
	);
	// Help: the studio's people get the walk-throughs with it; a client gets the answers and the studio's contact.
	const help = $derived<MenuEntry[]>(
		data.me.side === 'studio' ? [{ label: 'Help', href: page.params.id ? `/help?project=${page.params.id}` : '/help' }] : [{ label: 'Help', href: '/help' }]
	);
	const leave = $derived<MenuEntry[]>(preview ? [{ label: 'Leave the preview', onselect: () => void exitPreview() }] : []);
	// The sidebar's account button (and More): Help, Sign out, and in a preview Leave the preview.
	const account = $derived<MenuEntry[]>([...help, { label: 'Sign out', onselect: () => void signOut() }, ...leave]);
	// Today's top bar keeps its account menu: whose it is, Settings, Help, Sign out.
	const settingsName = $derived(countLabel('Settings', settingsLabel(problems).view));
	const topAccount = $derived<MenuEntry[]>([
		{ type: 'label', label: data.me.display_name },
		{ label: settingsName, href: data.me.side === 'studio' ? settingsHref : '/settings/notifications' },
		...help,
		{ type: 'separator' },
		{ label: 'Sign out', onselect: () => void signOut() },
		...leave
	]);
	// A table page (People, Companies, Today) asks for `width: 'table'` from its load: 1,600 px.
	const width = $derived(
		page.error ? 'read' : page.data.width === 'read' ? 'read' : page.data.width === 'table' ? 'table' : page.data.width === 'list' ? 'list' : 'wide'
	);

	let moreOpen = $state(false);
	// The counts that live inside More (not on the bar), and Settings' problems there: a dot on More.
	const more = $derived.by(() => {
		const onBar = new Set(barItems(groups).map((i) => i.href));
		const inside = menu.flatMap((g) => g.items).filter((i) => !onBar.has(i.href));
		return moreMark(settingsMode ? inside : [...inside, { label: 'Settings', count: 'problems' as const }], counts.value, problems);
	});
	let moreButton = $state<HTMLButtonElement>();
	afterNavigate(() => (moreOpen = false));
	// A walk-through step on a menu item that is not in the phone's bottom bar: More opens first.
	onMount(() => {
		guides.openMenu = () => {
			if (wide !== false || topShell) return false;
			moreOpen = true;
			return true;
		};
		return () => (guides.openMenu = null);
	});

	// Once per visit: send the browser's time zone when it differs from what we hold (never over
	// one the person chose), and show the WhatsApp notice to someone with a phone who has not
	// seen it. A preview is read-only and shows neither.
	let whatsappPhone = $state<string | null>(null);
	onMount(() => {
		if (data.me.preview_of) return;
		void (async () => {
			try {
				const res = await api(fetch, '/api/me/notify');
				if (!res.ok) return;
				const s = (await res.json()) as NotifySettings;
				// The zone the person chose (or we stored) wins over the browser's for reading times.
				if (s.time_zone.source === 'manual') setReactiveZone(s.time_zone.tz);
				const detected = detectTimeZone();
				if (detected && shouldSendTimeZone(detected, s.time_zone)) {
					await sendJson(fetch, 'PUT', '/api/me/time-zone', { tz: detected, source: 'browser' });
				}
				if (firstSignInNoticeDue(s)) whatsappPhone = s.whatsapp.phone ?? '';
			} catch {
				// Offline or restarting: the next visit tries again.
			}
		})();
	});

	async function signOut() {
		await api(fetch, '/api/auth/sign-out', { method: 'POST' });
		await goto('/sign-in');
		// The next person on this tab must not find what this one was typing (XSEC-11).
		clearDrafts();
		watchQc(null);
		assistant.clear();
		await invalidateAll();
	}

	/** Leave a preview. The session changes, so reload everything. */
	async function exitPreview() {
		// The preview may already have ended in another tab: then just show the Admin's view again
		// (an exit without a preview would end the session).
		const now = await api(fetch, '/api/me');
		if (now.ok && !(await now.json()).preview_of) {
			window.location.assign('/');
			return;
		}
		const res = await api(fetch, '/api/admin/preview/exit', { method: 'POST' });
		window.location.assign(res.status === 204 ? '/settings/people' : '/sign-in');
	}
</script>

<svelte:window bind:innerWidth />

{#snippet sidebarSetup({ folded }: { folded: boolean })}<SetupBlock block={setupBlock} {folded} />{/snippet}
{#snippet moreSetup({ onclose }: { onclose: () => void })}<SetupBlock block={setupBlock} onclick={onclose} />{/snippet}

{#if data.me.preview_of}
	<PreviewBanner name={data.me.display_name} role={data.me.preview_of.role_name} onexit={exitPreview} bind:height={bannerHeight} />
{/if}

<LiveInvalidator />

<a class="skip-link" href="#main">Skip to content</a>
{#if topShell}
	<div class="app top" class:previewing={preview} data-shell="top">
		<TopBar person={data.me.display_name} account={topAccount} focused={page.data.topBar} mark={problems > 0 ? settingsName : ''} helpHref={data.me.side === 'client' ? '/help' : undefined}>
			{#snippet phone()}<PhonePill />{/snippet}
			{#snippet ask()}<AskButton />{/snippet}
			{#snippet bell()}<NoticeBell readOnly={preview} />{/snippet}
		</TopBar>
		<LiveStatus />
		{#if data.me.side === 'client'}<Loading />{:else}<NavProgress />{/if}
		{#if whatsappPhone !== null}
			<WhatsAppNotice phone={whatsappPhone || undefined} ondone={() => (whatsappPhone = null)} />
		{/if}
		<main class="content" id="main" tabindex="-1">
			{@render children()}
		</main>
	</div>
{:else}
	<div class="app side" class:previewing={preview} data-shell="sidebar">
		{#if wide !== false}
			<div class="wide-only">
				<Sidebar
					groups={menu}
					mode={settingsMode ? 'settings' : 'main'}
					{brand}
					person={data.me.display_name}
					role={data.me.role_name ?? null}
					{account}
					folded={fold.folded}
					onfold={() => fold.toggle()}
					{backHref}
					counts={counts.value}
					{settingsHref}
					{problems}
					readOnly={preview}
					setup={setupBlock ? sidebarSetup : undefined}
				/>
			</div>
		{/if}
		<div class="column">
			{#if wide !== true}
				<div class="phone-only"><TopStrip {brand} readOnly={preview} /></div>
			{/if}
			<LiveStatus />
			<NavProgress />
			{#if whatsappPhone !== null}
				<WhatsAppNotice phone={whatsappPhone || undefined} ondone={() => (whatsappPhone = null)} />
			{/if}
			<main class="content" class:read={width === 'read'} class:table={width === 'table'} class:list={width === 'list'} class:calling={callingLayout.open} id="main" tabindex="-1" bind:this={mainEl}>
				{#if settingsMode && wide !== true}
					<!-- A phone has no Settings menu beside the page: this small link opens the grouped list of
					     every settings page (More, in Settings mode), from any settings page (review 10, menu 5). -->
					<div class="phone-only">
						<button type="button" class="settings-back" aria-haspopup="dialog" onclick={() => (moreOpen = true)} data-testid="settings-list-link">
							<Icon path={CHEVRON_LEFT} size={18} />Settings
						</button>
					</div>
				{/if}
				{@render children()}
			</main>
			{#if wide !== true && !leadBar.open}
				<!-- A lead's own bar (Call · Log outcome · …) takes this place while the lead is open. -->
				<div class="phone-only">
					<BottomBar items={barItems(groups)} counts={counts.value} onmore={() => (moreOpen = true)} {moreOpen} {more} bind:moreButton />
				</div>
			{/if}
		</div>
	</div>
	{#if wide !== true}
		<MoreSheet
			bind:open={moreOpen}
			groups={menu}
			settings={settingsHref}
			{account}
			person={data.me.display_name}
			role={data.me.role_name ?? null}
			counts={counts.value}
			{problems}
			mode={settingsMode ? 'settings' : 'main'}
			{backHref}
			bar={settingsMode ? [] : barItems(groups).map((i) => i.href)}
			setup={setupBlock ? moreSetup : undefined}
			returnFocus={() => moreButton}
		/>
	{/if}
{/if}

{#if usesSales(data.me)}
	<PhoneDock />
	<Reminders />
	<NeedsEmailCard />
	<WrapUpHost />
	<InboxWatch />
{/if}
<!-- Find (Ctrl K, the sidebar's Find, the phone's magnifier): the studio's people only (the API
     answers a client with Not found). -->
{#if data.me.side === 'studio'}
	<Find {groups} settings={settingsMenu} />
{/if}
<AskPanel />
<GuideOverlay />

<style>
	.content:focus {
		outline: none;
	}
	/* Today's top bar (a client, the review room): the page centred under it, as before. No more
	   specific than `.content` was, so a page's own rule (the review room's) still wins. */
	:where(.top) .content {
		max-width: calc(var(--page) + 2 * var(--space-5));
		margin: 0 auto;
		padding: var(--space-5) var(--space-5) var(--space-8);
	}
	@media (max-width: 767px) {
		:where(.top) .content {
			padding: var(--space-4) var(--space-4) var(--space-7);
		}
	}

	/* The sidebar shell: the sidebar, then the page's column. */
	.side {
		display: flex;
		align-items: flex-start;
	}
	.column {
		flex: 1;
		min-width: 0;
	}
	/* One left edge for every page (review 3.1). The frame is the wide width (1,120 px) centred in
	   the page area (the owner, 12 Dec 2026: a wide monitor must not leave all its spare width on
	   the right); every page starts at the frame's left edge, whatever its own width. A reading page
	   (720 px), a settings list (56 rem) and a narrow form end sooner; a table (up to 1,600 px) and
	   the calling layout run on to the right as far as the area allows. With no spare width a page
	   starts 32 px from the sidebar (16 px on a phone). */
	:where(.side) .content {
		--frame: calc(var(--page) + 2 * var(--space-6));
		max-width: var(--frame);
		margin: 0 0 0 max(0px, calc((100% - var(--frame)) / 2));
		padding: var(--space-5) var(--space-6) var(--space-8);
	}
	:where(.side) .content.read {
		max-width: calc(var(--read) + 2 * var(--space-6));
	}
	/* A settings list (People, Roles, Clients): 56 rem, so a row's name and its last cells stay
	   within sight of each other (one rule: a settings form is 720 px, a settings list 56 rem). */
	:where(.side) .content.list {
		max-width: calc(56rem + 2 * var(--space-6));
	}
	/* A table page: up to 1,600 px, so more columns fit before the table scrolls sideways. It is
	   centred in the page area, not pushed in from the frame's left edge: a table that started at
	   the frame's edge and then ran to the right edge left a gap beside the sidebar and none on the
	   other side (owner, 18 Dec 2026). With no spare width it starts 32 px from the sidebar. */
	:where(.side) .content.table {
		max-width: calc(1600px + 2 * var(--space-6));
		margin: 0 auto;
	}
	/* The calling layout (Part 4): the wide page plus the 280 px queue column and its gap. */
	:where(.side) .content.calling {
		max-width: calc(var(--page) + 280px + var(--space-6) + 2 * var(--space-6));
	}
	@media (max-width: 767px) {
		:where(.side) .content {
			--frame: calc(var(--page) + 2 * var(--space-4));
			max-width: var(--frame);
			padding: var(--space-4) var(--space-4) var(--space-7);
		}
		:where(.side) .content.read {
			max-width: calc(var(--read) + 2 * var(--space-4));
		}
		:where(.side) .content.table {
			max-width: calc(1600px + 2 * var(--space-4));
		}
		:where(.side) .content.list {
			max-width: calc(56rem + 2 * var(--space-4));
		}
	}
	.settings-back {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		min-height: var(--hit);
		margin: calc(-1 * var(--space-2)) 0 var(--space-1) calc(-1 * var(--space-2));
		padding: 0 var(--space-2);
		border: 0;
		background: none;
		color: var(--text-2);
		font: var(--t-label);
		cursor: pointer;
	}
	.settings-back:hover {
		color: var(--text-strong);
	}
	/* Before hydration both are drawn: only the one that fits shows. */
	.wide-only,
	.phone-only {
		display: contents;
	}
	@media (max-width: 767px) {
		.wide-only {
			display: none;
		}
	}
	@media (min-width: 768px) {
		.phone-only {
			display: none;
		}
	}

	/* The call card's room at the foot of the page (`--call-space`, written by the card), the
	   needs-email card's or pill's (`--needs-email-space`) and the "call not logged yet" banner's
	   (`--wrapup-space`, round 4, ui no. 2: a phone page's last 90 px sat under it), so the last
	   row's buttons and fields can scroll clear of them. Each is written on <html> only while its
	   card shows. */
	.content {
		padding-bottom: calc(var(--space-8) + var(--call-space) + var(--needs-email-space, 0px) + var(--wrapup-space, 0px));
	}
	@media (max-width: 767px) {
		.content {
			padding-bottom: calc(var(--space-7) + var(--call-space) + var(--needs-email-space, 0px) + var(--wrapup-space, 0px));
		}
	}

	/* A table page's grid is fitted to the window: only `--table-foot` under it, the room the grid
	   itself leaves (small laptops, 29 Dec), so its page does not scroll. */
	@media (min-width: 768px) {
		.content:has(:global([data-testid='data-table'] > [role='grid'])) {
			padding-bottom: calc(var(--table-foot) + var(--call-space) + var(--needs-email-space, 0px) + var(--wrapup-space, 0px));
		}
	}

	/* The offline line and the WhatsApp notice: the top of the page area, lined up with the page. */
	:where(.side) :global(.live-status p),
	:where(.side) :global(.wa-notice .inner) {
		max-width: calc(var(--page) + 2 * var(--space-6));
		margin: 0 0 0 max(0px, calc((100% - var(--page) - 2 * var(--space-6)) / 2));
		padding-inline: var(--space-6);
	}
	@media (max-width: 767px) {
		:where(.side) :global(.live-status p),
		:where(.side) :global(.wa-notice .inner) {
			padding-inline: var(--space-4);
		}
	}

	/* A side panel (or the Ask panel) is open beside the page: the page narrows and stays usable.
	   Beside the sidebar the page starts at the sidebar, so it gives up the panel's width; under
	   today's top bar it is centred, so it moves over only as far as it must. */
	@media (min-width: 1024px) {
		:global(html[data-panel]) :where(.side) .content {
			margin-right: var(--panel);
		}
		:global(html[data-panel]) :where(.top) .content {
			margin-right: max(var(--panel), calc((100vw - var(--page)) / 2 - var(--space-5)));
		}
	}
</style>
