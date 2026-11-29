<script lang="ts">
	import { invalidateAll } from '$app/navigation';
	import { api, postJson } from '$lib/api/client';
	import { errorText } from '$lib/admin/errors';
	import type { components } from '$lib/api/schema';

	type User = components['schemas']['AdminUserView'];

	let { data } = $props();

	let message = $state('');
	let notice = $state('');
	let confirming = $state<User | null>(null);
	let dialog: HTMLDialogElement | undefined = $state();

	const STATUS: Record<string, string> = {
		active: 'Active',
		invited: 'Invited',
		deactivated: 'Deactivated'
	};

	function lastActive(u: User): string {
		return u.last_active_at ? new Date(u.last_active_at).toLocaleString() : 'Never';
	}

	/** Run an API call; show its failure in plain language, or refresh the list on success. */
	async function run(call: () => Promise<Response>, done = '') {
		message = '';
		notice = '';
		const res = await call();
		if (res.ok) {
			notice = done;
			await invalidateAll();
		} else {
			message = await errorText(res);
		}
		return res.ok;
	}

	function patch(u: User, body: Record<string, unknown>) {
		return api(fetch, `/api/admin/users/${u.id}`, {
			method: 'PATCH',
			headers: { 'content-type': 'application/json' },
			body: JSON.stringify(body)
		});
	}

	function askDeactivate(u: User) {
		confirming = u;
		dialog?.showModal();
	}

	async function confirmDeactivate() {
		const u = confirming;
		dialog?.close();
		confirming = null;
		if (u) await run(() => patch(u, { status: 'deactivated' }), `${u.display_name} was deactivated.`);
	}

	async function previewAs(u: User) {
		message = '';
		const res = await api(fetch, `/api/admin/preview/${u.id}`, { method: 'POST' });
		if (res.status === 204) {
			// The session changed: reload so everything shows what they see.
			window.location.assign('/');
		} else {
			message = await errorText(res);
		}
	}

	async function resend(u: User) {
		if (!u.pending_invitation_id) return;
		await run(
			() => api(fetch, `/api/admin/invitations/${u.pending_invitation_id}/resend`, { method: 'POST' }),
			`The invitation to ${u.display_name} was sent again.`
		);
	}

	async function revoke(u: User) {
		if (!u.pending_invitation_id) return;
		await run(
			() => api(fetch, `/api/admin/invitations/${u.pending_invitation_id}`, { method: 'DELETE' }),
			`The invitation to ${u.display_name} was withdrawn.`
		);
	}

	async function changeRole(u: User, event: Event) {
		const role_id = (event.currentTarget as HTMLSelectElement).value;
		if (!(await run(() => patch(u, { role_id }), `${u.display_name}'s role was changed.`))) {
			(event.currentTarget as HTMLSelectElement).value = u.role_id ?? '';
		}
	}
</script>

<svelte:head>
	<title>People · Xperienz</title>
</svelte:head>

<div class="head">
	<h1>People</h1>
	<a class="btn" href="/admin/people/invite">Invite someone</a>
</div>

{#if message}
	<p class="error-text" role="alert">{message}</p>
{/if}
{#if notice}
	<p role="status">{notice}</p>
{/if}

<div class="scroll">
	<table>
		<thead>
			<tr>
				<th scope="col">Name</th>
				<th scope="col">Side</th>
				<th scope="col">Role</th>
				<th scope="col">Status</th>
				<th scope="col">Last active</th>
				<th scope="col">Access ends</th>
				<th scope="col"><span class="sr-only">Actions</span></th>
			</tr>
		</thead>
		<tbody>
			{#each data.users as u (u.id)}
				<tr>
					<th scope="row">
						{u.display_name}
						<span class="muted contact">{u.email ?? u.phone ?? ''}</span>
					</th>
					<td>{u.side === 'studio' ? 'Studio' : 'Client'}</td>
					<td>
						{#if u.side === 'studio' && data.roles.length > 0 && u.status !== 'deactivated'}
							<select
								class="field slim"
								aria-label={`Role for ${u.display_name}`}
								value={u.role_id ?? ''}
								onchange={(e) => changeRole(u, e)}
							>
								{#each data.roles as r (r.id)}
									<option value={r.id}>{r.name}</option>
								{/each}
							</select>
						{:else}
							{u.role_name ?? 'Per project'}
						{/if}
					</td>
					<td>{STATUS[u.status] ?? u.status}</td>
					<td>{lastActive(u)}</td>
					<td>{u.access_ends_on ?? '—'}</td>
					<td class="actions">
						{#if u.status === 'active' && u.id !== data.me.user_id}
							<button type="button" class="btn secondary slim" onclick={() => previewAs(u)}>Preview as</button>
						{/if}
						{#if u.pending_invitation_id}
							<button type="button" class="btn secondary slim" onclick={() => resend(u)}>Resend</button>
							<button type="button" class="btn secondary slim" onclick={() => revoke(u)}>Revoke</button>
						{/if}
						{#if u.status === 'active'}
							<button type="button" class="btn secondary slim" onclick={() => askDeactivate(u)}>Deactivate</button>
						{:else if u.status === 'deactivated'}
							<button
								type="button"
								class="btn secondary slim"
								onclick={() => run(() => patch(u, { status: 'active' }), `${u.display_name} was reactivated.`)}
								>Reactivate</button
							>
						{/if}
					</td>
				</tr>
			{/each}
		</tbody>
	</table>
</div>

<dialog bind:this={dialog} aria-labelledby="confirm-h" onclose={() => (confirming = null)}>
	<h2 id="confirm-h">Deactivate {confirming?.display_name}?</h2>
	<p class="muted">
		They are signed out straight away and can't sign in again until you reactivate them. Their
		history stays.
	</p>
	<div class="buttons">
		<button type="button" class="btn secondary" onclick={() => dialog?.close()}>Cancel</button>
		<button type="button" class="btn" onclick={confirmDeactivate}>Deactivate</button>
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
	.scroll {
		overflow-x: auto;
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
	}
	table {
		width: 100%;
		border-collapse: collapse;
		min-width: 46rem;
	}
	th,
	td {
		padding: var(--space-3) var(--space-4);
		text-align: left;
		vertical-align: middle;
		border-bottom: 1px solid var(--border);
	}
	thead th {
		color: var(--text-2);
		font-weight: 500;
		font-size: 0.85rem;
	}
	tbody tr:last-child th,
	tbody tr:last-child td {
		border-bottom: 0;
	}
	tbody th {
		color: var(--text-strong);
		font-weight: 600;
	}
	.contact {
		display: block;
		font-weight: 400;
		font-size: 0.85rem;
	}
	.actions {
		display: flex;
		gap: var(--space-2);
		flex-wrap: wrap;
		justify-content: flex-end;
	}
	.slim {
		min-height: 36px;
		padding: 0 var(--space-3);
		font-size: 0.9rem;
	}
	select.slim {
		min-width: 8rem;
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
	.buttons {
		display: flex;
		gap: var(--space-3);
		justify-content: flex-end;
		margin-top: var(--space-4);
	}
</style>
