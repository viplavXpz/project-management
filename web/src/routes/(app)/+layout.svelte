<script lang="ts">
	import { goto, invalidateAll } from '$app/navigation';
	import { onMount } from 'svelte';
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
	import { landing, mainLinks, usesSales } from '$lib/nav';
	// Sales CRM: the phone, the call card, call-back reminders and the wrap-up stay on every page
	// for people in sales (design §8.1, §7.3); they render nothing for anyone else.
	import PhoneDock from '$lib/sales/calls/PhoneDock.svelte';
	import PhonePill from '$lib/sales/calls/PhonePill.svelte';
	import Reminders from '$lib/sales/day/Reminders.svelte';
	import WrapUpHost from '$lib/sales/people/WrapUpHost.svelte';
	import type { WorkView } from '$lib/work/types';
	import { adminAccess, firstAdminPage } from '$lib/admin/access';
	import { healthDot, refreshHealthDot } from '$lib/admin/health-dot.svelte';
	import { adminMenuLabel } from '$lib/admin/health';
	import { page } from '$app/state';
	import Loading from '$lib/client/Loading.svelte';
	import NavProgress from '$lib/ui/NavProgress.svelte';
	import { trackBack } from '$lib/ui/back-history.svelte';
	// AI helper: the Ask button (lane 2) and the walk-through overlay (lane 1).
	import AskButton from '$lib/assistant/AskButton.svelte';
	import AskPanel from '$lib/assistant/Panel.svelte';
	import { assistant } from '$lib/assistant/instance';
	import GuideOverlay from '$lib/guides/Overlay.svelte';

	let { data, children } = $props();

	// The page before this one, for the "← Back" link of detail pages.
	trackBack();

	const access = $derived(adminAccess(data.me.studio_caps));
	const adminHref = $derived(firstAdminPage(access));
	// Admins only: how many things are wrong, from the system report that Health reads too.
	const problems = $derived(access.system && !data.me.preview_of ? (healthDot.count ?? 0) : 0);
	onMount(() => {
		if (!access.system || data.me.preview_of) return;
		void refreshHealthDot();
		const timer = setInterval(() => void refreshHealthDot(), 5 * 60_000);
		return () => clearInterval(timer);
	});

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

	const links = $derived(mainLinks(data.me, page.url.pathname, hasWork));
	const account = $derived<MenuEntry[]>([
		{ type: 'label', label: data.me.display_name },
		{ label: 'Settings', href: '/settings/notifications' },
		// Help and its walk-throughs are for the studio's people only.
		...(data.me.side === 'studio' ? [{ label: 'Help', href: page.params.id ? `/help?project=${page.params.id}` : '/help' }] : []),
		...(adminHref ? [{ label: adminMenuLabel(problems), href: access.health && problems > 0 ? '/admin/health' : adminHref }] : []),
		{ type: 'separator' },
		{ label: 'Sign out', onselect: () => void signOut() }
	]);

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
		window.location.assign(res.status === 204 ? '/admin/people' : '/sign-in');
	}
</script>

{#if data.me.preview_of}
	<PreviewBanner name={data.me.display_name} role={data.me.preview_of.role_name} onexit={exitPreview} />
{/if}

<LiveInvalidator />

<a class="skip-link" href="#main">Skip to content</a>
<div class="app" class:previewing={!!data.me.preview_of}>
	<TopBar {links} person={data.me.display_name} {account} focused={page.data.topBar} mark={problems > 0 ? adminMenuLabel(problems) : ''}>
		{#snippet phone()}<PhonePill />{/snippet}
		{#snippet ask()}<AskButton />{/snippet}
		{#snippet bell()}<NoticeBell readOnly={!!data.me.preview_of} />{/snippet}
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

{#if usesSales(data.me)}
	<PhoneDock />
	<Reminders />
	<WrapUpHost />
{/if}
<AskPanel />
<GuideOverlay />

<style>
	.content {
		max-width: calc(var(--page) + 2 * var(--space-5));
		margin: 0 auto;
		padding: var(--space-5) var(--space-5) var(--space-8);
	}
	.content:focus {
		outline: none;
	}
	@media (max-width: 767px) {
		.content {
			padding: var(--space-4) var(--space-4) var(--space-7);
		}
	}
	/* A side panel is open beside the page: the page moves over and stays usable. */
	@media (min-width: 1024px) {
		:global(html[data-panel]) .content {
			margin-right: max(var(--panel), calc((100vw - var(--page)) / 2 - var(--space-5)));
		}
	}
</style>
