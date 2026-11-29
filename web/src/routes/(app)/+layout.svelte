<script lang="ts">
	import { goto, invalidateAll } from '$app/navigation';
	import { api } from '$lib/api/client';
	import PreviewBanner from '$lib/components/PreviewBanner.svelte';

	let { data, children } = $props();

	const caps = $derived(data.me.studio_caps);
	const isAdmin = $derived(
		caps.includes('users.manage') || caps.includes('roles.manage') || caps.includes('settings.manage')
	);
	// Land on the first admin screen this person may open.
	const adminHref = $derived(
		caps.includes('users.manage')
			? '/admin/people'
			: caps.includes('roles.manage')
				? '/admin/roles'
				: '/admin/calendar'
	);

	async function signOut() {
		await api(fetch, '/api/auth/sign-out', { method: 'POST' });
		await goto('/sign-in');
		await invalidateAll();
	}

	/** Leave a preview. The session changes, so reload everything. */
	async function exitPreview() {
		const res = await api(fetch, '/api/admin/preview/exit', { method: 'POST' });
		window.location.assign(res.status === 204 ? '/admin/people' : '/sign-in');
	}
</script>

{#if data.me.preview_of}
	<PreviewBanner name={data.me.display_name} onexit={exitPreview} />
{/if}

<div class="app">
	<header class="bar">
		<a class="brand" href="/">Xperienz</a>
		<nav aria-label="Main">
			<a href="/">Projects</a>
			{#if isAdmin}
				<a href={adminHref}>Admin</a>
			{/if}
		</nav>
		<div class="who">
			<span class="muted name">{data.me.display_name}</span>
			<button type="button" class="btn secondary small" onclick={signOut}>Sign out</button>
		</div>
	</header>
	<main class="content">
		{@render children()}
	</main>
</div>

<style>
	.bar {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-3) var(--space-5);
		padding: var(--space-3) var(--space-4);
		background: var(--surface-1);
		border-bottom: 1px solid var(--border);
	}
	.brand {
		color: var(--accent);
		font-weight: 700;
		letter-spacing: 0.12em;
		text-transform: uppercase;
		font-size: 0.85rem;
		text-decoration: none;
	}
	nav {
		flex: 1;
		display: flex;
		gap: var(--space-5);
	}
	nav a {
		color: var(--text-strong);
		text-decoration: none;
	}
	nav a:hover {
		color: var(--accent);
	}
	.who {
		display: flex;
		align-items: center;
		gap: var(--space-3);
	}
	.small {
		min-height: 36px;
		padding: 0 var(--space-4);
	}
	.name {
		max-width: 12rem;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.content {
		max-width: 72rem;
		margin: 0 auto;
		padding: var(--space-5) var(--space-4);
	}
</style>
