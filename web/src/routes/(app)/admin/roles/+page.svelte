<script lang="ts">
	import { api } from '$lib/api/client';
	import { errorText } from '$lib/admin/errors';
	import type { components } from '$lib/api/schema';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { NETWORK_ERROR, createMutator, messageOf } from '$lib/ui/mutate.svelte';

	type Role = components['schemas']['RoleView'];

	let { data } = $props();

	let message = $state('');
	const mutator = createMutator();
	let heading: HTMLElement | undefined = $state();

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
			// The role's card is gone: focus goes to the page heading.
			fallback: () => heading
		});
		message = messageOf(result);
	}
</script>

<svelte:head>
	<title>Roles · Xperienz</title>
</svelte:head>

<div class="head">
	<h1 tabindex="-1" bind:this={heading}>Roles</h1>
	<a class="btn" href={`/admin/roles/new?side=${data.side}`}>New {sideLabel} role</a>
</div>

<!-- Two links to two lists (not tabs): the current one is marked as the current page. -->
<nav class="seg" aria-label="Role type">
	<a href="/admin/roles?side=studio" aria-current={data.side === 'studio' ? 'page' : undefined}>Studio</a>
	<a href="/admin/roles?side=client" aria-current={data.side === 'client' ? 'page' : undefined}>Client</a>
</nav>

<FormMessage {message} />

<ul class="list">
	{#each data.roles as r (r.id)}
		<li class="card">
			<div class="top">
				<h2>{r.name}</h2>
				<span class="badge">{r.is_builtin ? 'Built-in' : 'Custom'}</span>
			</div>
			<p class="muted">
				{#if data.side === 'studio'}
					{r.project_scope === 'all' ? 'All projects' : 'Assigned projects only'} ·
				{/if}
				<span class="nowrap">{r.caps.length} permissions</span> ·
				<span class="nowrap">{r.member_count}&nbsp;{r.member_count === 1 ? 'person' : 'people'}</span>
			</p>
			<div class="buttons">
				<a class="btn secondary slim" href={`/admin/roles/${r.id}`} aria-label="Edit {r.name}">Edit</a>
				<a class="btn secondary slim" href={`/admin/roles/new?side=${r.side}&copy_from=${r.id}`} aria-label="Copy {r.name}">Copy</a>
				{#if canPreview && data.side === 'studio'}
					<button type="button" class="btn secondary slim" aria-disabled={mutator.busy ? 'true' : undefined} aria-label="Preview as {r.name}" onclick={() => previewAs(r)}>Preview as</button>
				{/if}
				{#if !r.is_builtin && r.deletable}
					<button type="button" class="btn secondary slim" aria-disabled={mutator.busy ? 'true' : undefined} aria-label="Delete {r.name}" onclick={() => askDelete(r)}>Delete</button>
				{/if}
			</div>
		</li>
	{/each}
</ul>


<style>
	.head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-4);
		flex-wrap: wrap;
		margin-bottom: var(--space-4);
	}
	.head h1 {
		margin: 0;
	}
	.seg {
		display: inline-flex;
		gap: var(--space-1);
		padding: var(--space-1);
		background: var(--surface-2);
		border-radius: 999px;
		margin-bottom: var(--space-4);
	}
	.seg a {
		padding: var(--space-2) var(--space-5);
		border-radius: 999px;
		color: var(--text-2);
		text-decoration: none;
	}
	.seg a[aria-current='page'] {
		background: var(--surface-3);
		color: var(--text-strong);
	}
	.list {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-4);
		grid-template-columns: repeat(auto-fill, minmax(min(100%, 20rem), 1fr));
	}
	.top {
		display: flex;
		justify-content: space-between;
		align-items: center;
		gap: var(--space-3);
	}
	h2 {
		font-size: 1.1rem;
		margin: 0;
	}
	.badge {
		font-size: 0.75rem;
		padding: 2px var(--space-3);
		border: 1px solid var(--border);
		border-radius: 999px;
		color: var(--text-2);
	}
	.buttons {
		display: flex;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.slim {
		min-height: 44px;
		padding: 0 var(--space-4);
	}
	.nowrap {
		white-space: nowrap;
	}
</style>
