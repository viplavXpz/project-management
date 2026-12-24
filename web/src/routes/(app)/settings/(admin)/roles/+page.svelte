<script lang="ts">
	import { api } from '$lib/api/client';
	import { errorText } from '$lib/admin/errors';
	import type { components } from '$lib/api/schema';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Status from '$lib/ui/Status.svelte';
	import type { MenuEntry } from '$lib/ui/types';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { NETWORK_ERROR, createMutator, messageOf } from '$lib/ui/mutate.svelte';

	type Role = components['schemas']['RoleView'];

	let { data } = $props();

	let message = $state('');
	const mutator = createMutator();

	const canPreview = $derived(data.me.studio_caps.includes('preview_as.use'));

	/** Preview as a role (SPEC-6): the app with that role's permissions, read-only. */
	async function previewAs(r: Role) {
		if (mutator.busy) return;
		message = '';
		try {
			const res = await api(fetch, `/api/admin/preview/role/${r.id}`, { method: 'POST' });
			if (res.status === 204) {
				window.location.assign('/');
			} else {
				message = await errorText(res);
			}
		} catch {
			message = NETWORK_ERROR;
		}
	}

	const sideLabel = $derived(data.side === 'client' ? 'client' : 'studio');

	function menu(r: Role): MenuEntry[] {
		// A sales role is fixed: it is not copied, and it cannot be previewed.
		if (r.area === 'sales') return [{ label: 'View', href: `/settings/roles/${r.id}` }];
		const items: MenuEntry[] = [{ label: 'Copy', href: `/settings/roles/new?side=${r.side}&copy_from=${r.id}` }];
		if (canPreview && data.side === 'studio') items.push({ label: 'Preview as', onselect: () => void previewAs(r) });
		if (!r.is_builtin && r.deletable) items.push({ label: 'Delete', danger: true, onselect: () => void askDelete(r) });
		return items;
	}

	/** One line on what a built-in role is for (a custom role has only what it is given). */
	const PURPOSE: Record<string, string> = {
		admin: 'Everything, including people, roles, health and the audit log.',
		lead: 'Sees every project and the schedule, shares with clients and records their answers.',
		artist: 'Works on the projects they are assigned to.',
		freelancer: 'Works on the projects they are given, until their access ends.'
	};
	const purpose = (r: Role) => (r.builtin_key ? PURPOSE[r.builtin_key] : undefined);

	/** What the role reaches: "All projects, 51 permissions" (the people are on the next line). */
	function detailText(r: Role): string {
		if (r.area === 'sales') return 'Sales only';
		const scope = data.side === 'studio' ? `${r.project_scope === 'all' ? 'All projects' : 'Assigned projects only'}, ` : '';
		return `${scope}${r.caps.length} ${r.caps.length === 1 ? 'permission' : 'permissions'}`;
	}
	const peopleText = (r: Role) => `${r.member_count} ${r.member_count === 1 ? 'person' : 'people'}`;

	async function askDelete(r: Role) {
		if (mutator.busy) return;
		const ok = await confirmAction({
			title: `Delete ${r.name}?`,
			body: "This can't be undone. Nobody is using this role.",
			confirmLabel: 'Delete',
			danger: true
		});
		if (!ok) return;
		message = '';
		const result = await mutator.run(() => api(fetch, `/api/admin/roles/${r.id}`, { method: 'DELETE' }), {
			done: `${r.name} was deleted.`,
			// The role's row is gone: focus goes to the page heading.
			fallback: () => document.querySelector<HTMLElement>('h1')
		});
		message = messageOf(result);
	}
</script>

<svelte:head>
	<title>Roles · Settings · Xperienz</title>
</svelte:head>

<PageHeader title="Roles">
	{#snippet side()}
		<a class="btn" href={`/settings/roles/new?side=${data.side}`}>New {sideLabel} role</a>
	{/snippet}
</PageHeader>

<!-- Two links to two lists (not tabs): the current one is marked as the current page. -->
<nav class="seg" aria-label="Role type">
	<a href="/settings/roles?side=studio" aria-current={data.side === 'studio' ? 'page' : undefined}>Studio</a>
	<a href="/settings/roles?side=client" aria-current={data.side === 'client' ? 'page' : undefined}>Client</a>
</nav>

<FormMessage {message} />

<List label={`${data.side === 'client' ? 'Client' : 'Studio'} roles`} count={data.roles.length} hideLabel>
	{#each data.roles as r (r.id)}
		<ListRow name={r.name} href={`/settings/roles/${r.id}`} menu={menu(r)} testid="role-row">
			{#snippet detail()}
				{#if purpose(r)}<span class="purpose">{purpose(r)}</span>{/if}
				<!-- Two lines that never break inside (UI audit 24 Dec, no. 22): what it reaches (and, on a
				     phone, Built-in or Custom), then the people with "See who". -->
				<span class="line">{detailText(r)}<span class="tag-phone">{r.is_builtin ? 'Built-in' : 'Custom'}</span><span class="sr-only">,</span></span>
				<span class="line who"
					>{peopleText(r)}{#if r.member_count > 0 && data.side === 'studio'}<a
							class="people-link"
							href={`/settings/people?role=${r.id}`}
							aria-label={`See who has ${r.name} (${peopleText(r)})`}>See who</a
						>{/if}</span
				>
			{/snippet}
			{#snippet status()}<span class="tag-wide">{#if r.is_builtin}<Status kind="neutral" text="Built-in" />{:else}<span class="kind">Custom</span>{/if}</span>{/snippet}
		</ListRow>
	{/each}
</List>

<style>
	.seg {
		display: flex;
		gap: var(--space-5);
		margin: 0 0 var(--space-4);
	}
	.seg a {
		display: inline-flex;
		align-items: center;
		min-height: var(--hit);
		color: var(--text-2);
		text-decoration: none;
		box-shadow: inset 0 -2px transparent;
	}
	.seg a[aria-current='page'] {
		color: var(--text-strong);
		box-shadow: inset 0 -2px var(--text-strong);
	}
	.purpose {
		display: block;
		color: var(--text);
	}
	/* A compact target: 28, 36 on touch (review 4.4). */
	.people-link {
		display: inline-flex;
		align-items: center;
		min-height: var(--hit-s);
		margin-left: var(--space-2);
	}
	.line {
		display: block;
	}
	.who {
		white-space: nowrap;
	}
	.tag-phone {
		display: none;
	}
	@media (max-width: 767px) {
		.tag-phone {
			display: inline;
			white-space: nowrap;
			color: var(--text-2);
		}
		.tag-phone::before {
			content: ' · ';
		}
		.tag-wide {
			display: none;
		}
	}
	.kind {
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
