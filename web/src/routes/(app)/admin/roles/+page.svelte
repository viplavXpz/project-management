<script lang="ts">
	import { invalidateAll } from '$app/navigation';
	import { api } from '$lib/api/client';
	import { errorText } from '$lib/admin/errors';
	import type { components } from '$lib/api/schema';

	type Role = components['schemas']['RoleView'];

	let { data } = $props();

	let message = $state('');
	let confirming = $state<Role | null>(null);
	let dialog: HTMLDialogElement | undefined = $state();

	const sideLabel = $derived(data.side === 'client' ? 'client' : 'studio');

	function askDelete(r: Role) {
		confirming = r;
		dialog?.showModal();
	}

	async function confirmDelete() {
		const r = confirming;
		dialog?.close();
		confirming = null;
		if (!r) return;
		message = '';
		const res = await api(fetch, `/api/admin/roles/${r.id}`, { method: 'DELETE' });
		if (res.ok) await invalidateAll();
		else message = await errorText(res);
	}
</script>

<svelte:head>
	<title>Roles · Xperienz</title>
</svelte:head>

<div class="head">
	<h1>Roles</h1>
	<a class="btn" href={`/admin/roles/new?side=${data.side}`}>New {sideLabel} role</a>
</div>

<div class="seg" role="tablist" aria-label="Role type">
	<a role="tab" href="/admin/roles?side=studio" aria-selected={data.side === 'studio'}>Studio</a>
	<a role="tab" href="/admin/roles?side=client" aria-selected={data.side === 'client'}>Client</a>
</div>

{#if message}
	<p class="error-text" role="alert">{message}</p>
{/if}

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
				{r.caps.length} permissions · {r.member_count}
				{r.member_count === 1 ? 'person' : 'people'}
			</p>
			<div class="buttons">
				<a class="btn secondary slim" href={`/admin/roles/${r.id}`}>Edit</a>
				<a class="btn secondary slim" href={`/admin/roles/new?side=${r.side}&copy_from=${r.id}`}>Copy</a>
				{#if !r.is_builtin && r.deletable}
					<button type="button" class="btn secondary slim" onclick={() => askDelete(r)}>Delete</button>
				{/if}
			</div>
		</li>
	{/each}
</ul>

<dialog bind:this={dialog} aria-labelledby="del-h" onclose={() => (confirming = null)}>
	<h2 id="del-h">Delete {confirming?.name}?</h2>
	<p class="muted">This can't be undone. Nobody is using this role.</p>
	<div class="buttons end">
		<button type="button" class="btn secondary" onclick={() => dialog?.close()}>Cancel</button>
		<button type="button" class="btn" onclick={confirmDelete}>Delete</button>
	</div>
</dialog>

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
	.seg a[aria-selected='true'] {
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
	.buttons.end {
		justify-content: flex-end;
		margin-top: var(--space-4);
	}
	.slim {
		min-height: 36px;
		padding: 0 var(--space-4);
	}
	dialog {
		max-width: 26rem;
		background: var(--surface-1);
		color: var(--text);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		padding: var(--space-5);
	}
	dialog::backdrop {
		background: rgba(0, 0, 0, 0.6);
	}
</style>
