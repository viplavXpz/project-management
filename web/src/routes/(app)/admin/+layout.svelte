<script lang="ts">
	import { page } from '$app/state';

	let { data, children } = $props();
</script>

<nav class="tabs" aria-label="Admin">
	{#if data.canManageUsers}
		<a href="/admin/people" aria-current={page.url.pathname.startsWith('/admin/people') ? 'page' : undefined}>People</a>
	{/if}
	{#if data.canManageRoles}
		<a href="/admin/roles" aria-current={page.url.pathname.startsWith('/admin/roles') ? 'page' : undefined}>Roles</a>
	{/if}
	{#if data.canManageClients}
		<a href="/admin/clients" aria-current={page.url.pathname.startsWith('/admin/clients') ? 'page' : undefined}>Clients</a>
	{/if}
	{#if data.canManageCalendar}
		<a href="/admin/calendar" aria-current={page.url.pathname.startsWith('/admin/calendar') ? 'page' : undefined}>Calendar</a>
	{/if}
	{#if data.canManageJobs}
		<a href="/admin/jobs" aria-current={page.url.pathname.startsWith('/admin/jobs') ? 'page' : undefined}>Jobs</a>
	{/if}
	{#if data.canSeeNotifications}
		<a href="/admin/notifications" aria-current={page.url.pathname.startsWith('/admin/notifications') ? 'page' : undefined}>Notifications</a>
	{/if}
	{#if data.canViewAudit}
		<a href="/admin/audit" aria-current={page.url.pathname.startsWith('/admin/audit') ? 'page' : undefined}>Audit</a>
	{/if}
	{#if data.canSeeSystem}
		<a href="/admin/system" aria-current={page.url.pathname.startsWith('/admin/system') ? 'page' : undefined}>System</a>
	{/if}
</nav>

{@render children()}

<style>
	.tabs {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin-bottom: var(--space-5);
		border-bottom: 1px solid var(--border);
	}
	.tabs a {
		padding: var(--space-3) var(--space-4);
		color: var(--text-2);
		text-decoration: none;
		border-bottom: 2px solid transparent;
		margin-bottom: -1px;
	}
	.tabs a[aria-current='page'] {
		color: var(--text-strong);
		border-bottom-color: var(--text-strong);
	}
</style>
