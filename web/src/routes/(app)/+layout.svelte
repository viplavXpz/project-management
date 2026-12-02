<script lang="ts">
	import { goto, invalidateAll } from '$app/navigation';
	import { onMount } from 'svelte';
	import { api, sendJson } from '$lib/api/client';
	import { clearDrafts } from '$lib/review/draft-store';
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
	import { adminAccess, firstAdminPage } from '$lib/admin/access';
	import { page } from '$app/state';

	let { data, children } = $props();

	// The Admin link leads to the first admin screen this person may open (none: no link).
	const adminHref = $derived(firstAdminPage(adminAccess(data.me.studio_caps)));
	const inAdmin = $derived(page.url.pathname.startsWith('/admin'));
	const inSchedule = $derived(page.url.pathname.startsWith('/schedule'));
	const inSettings = $derived(page.url.pathname.startsWith('/settings'));
	const inMyWork = $derived(page.url.pathname.startsWith('/my-work'));
	// Plan 5: the studio schedule, for people who may see the whole of it.
	const canSchedule = $derived(data.me.studio_caps.includes('schedule.view_all'));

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
<div class="app">
	<header class="bar">
		<div class="bar-inner">
			<a class="brand" href="/">Xperienz</a>
			<nav aria-label="Main">
				<a href="/" aria-current={!inAdmin && !inSchedule && !inMyWork ? 'page' : undefined}>Projects</a>
				{#if data.me.side === 'studio'}
					<a href="/my-work" aria-current={inMyWork ? 'page' : undefined}>My work</a>
				{/if}
				{#if canSchedule}
					<a href="/schedule" aria-current={inSchedule ? 'page' : undefined}>Schedule</a>
				{/if}
				{#if adminHref}
					<a href={adminHref} aria-current={inAdmin ? 'page' : undefined}>Admin</a>
				{/if}
			</nav>
			<div class="who">
				<NoticeBell readOnly={!!data.me.preview_of} />
				<a class="settings-link" href="/settings/notifications" aria-current={inSettings ? 'page' : undefined}>Settings</a>
				<span class="muted name" title={data.me.display_name}>{data.me.display_name}</span>
				<button type="button" class="btn secondary small" onclick={signOut}>Sign out</button>
			</div>
		</div>
	</header>
	<LiveStatus />
	{#if whatsappPhone !== null}
		<WhatsAppNotice phone={whatsappPhone || undefined} ondone={() => (whatsappPhone = null)} />
	{/if}
	<main class="content" id="main" tabindex="-1">
		{@render children()}
	</main>
</div>

<style>
	.bar {
		background: var(--surface-1);
		border-bottom: 1px solid var(--border);
	}
	/* The header lines up with the page content at every width. */
	.bar-inner {
		max-width: 72rem;
		margin: 0 auto;
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-5);
		padding: var(--space-2) var(--space-4);
	}
	.brand {
		color: var(--text-strong);
		font-weight: 700;
		letter-spacing: 0.12em;
		text-transform: uppercase;
		font-size: 13px;
		text-decoration: none;
	}
	.brand,
	nav a {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
	}
	nav {
		flex: 1;
		display: flex;
		gap: var(--space-5);
	}
	nav a {
		color: var(--text-2);
		text-decoration: none;
		border-bottom: 2px solid transparent;
	}
	nav a[aria-current='page'] {
		color: var(--text-strong);
		border-bottom-color: var(--text-strong);
	}
	nav a:hover {
		color: var(--text-strong);
	}
	.who {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-width: 0;
		margin-left: auto;
	}
	/* QA3-17: words never break letter by letter at 375 px; the name shortens instead, and the
	   person's part moves to its own line when there is no room. */
	.brand,
	nav a,
	.who .btn {
		white-space: nowrap;
		overflow-wrap: normal;
		word-break: normal;
		flex-shrink: 0;
	}
	nav {
		min-width: max-content;
	}
	.settings-link {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
		color: var(--text-2);
		text-decoration: none;
		white-space: nowrap;
	}
	.settings-link:hover,
	.settings-link[aria-current='page'] {
		color: var(--text-strong);
	}
	.name {
		max-width: 12rem;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		overflow-wrap: normal;
	}
	@media (max-width: 480px) {
		.bar-inner {
			gap: 0 var(--space-4);
		}
		.name {
			max-width: 9rem;
		}
	}
	.content {
		max-width: 72rem;
		margin: 0 auto;
		padding: var(--space-5) var(--space-4);
	}
	.content:focus {
		outline: none;
	}
</style>
