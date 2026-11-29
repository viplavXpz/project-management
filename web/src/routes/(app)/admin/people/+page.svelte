<script lang="ts">
	import { onMount } from 'svelte';
	import { api } from '$lib/api/client';
	import { errorText } from '$lib/admin/errors';
	import type { components } from '$lib/api/schema';
	import { formatDay, formatInstant, istToday } from '$lib/format';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { NETWORK_ERROR, createMutator, messageOf } from '$lib/ui/mutate.svelte';

	type User = components['schemas']['AdminUserView'];

	let { data } = $props();

	let message = $state('');
	const mutator = createMutator();
	const waiting = $derived(mutator.busy ? 'true' : undefined);
	let ready = $state(false);
	onMount(() => (ready = true));
	const canPreview = $derived(data.me.studio_caps.includes('preview_as.use'));
	// Freelancer access can end today at the earliest (studio time).
	const today = istToday();

	function status(u: User): string {
		if (u.status === 'invited' && !u.pending_invitation_id) return 'Invitation cancelled';
		if (u.status === 'active' && u.access_ended) return 'Access ended';
		return { active: 'Active', invited: 'Invited', deactivated: 'Deactivated' }[u.status] ?? u.status;
	}

	/** Run an API call: its failure in plain language next to the table, or a toast and a reload. */
	async function run(call: () => Promise<Response>, done = '') {
		message = '';
		const result = await mutator.run(call, { done });
		message = messageOf(result);
		return result;
	}

	function patch(u: User, body: Record<string, unknown>) {
		return api(fetch, `/api/admin/users/${u.id}`, {
			method: 'PATCH',
			headers: { 'content-type': 'application/json' },
			body: JSON.stringify(body)
		});
	}

	async function deactivate(u: User) {
		if (mutator.busy) return;
		const ok = await confirmAction({
			title: `Deactivate ${u.display_name}?`,
			body: "They are signed out straight away and can't sign in again until you reactivate them. Their history stays.",
			confirmLabel: 'Deactivate',
			danger: true
		});
		if (ok) await run(() => patch(u, { status: 'deactivated' }), `${u.display_name} was deactivated.`);
	}

	async function previewAs(u: User) {
		if (mutator.busy) return;
		message = '';
		try {
			const res = await api(fetch, `/api/admin/preview/${u.id}`, { method: 'POST' });
			if (res.status === 204) {
				// The session changed: reload so everything shows what they see.
				window.location.assign('/');
			} else {
				message = await errorText(res);
			}
		} catch {
			message = NETWORK_ERROR;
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
		if (!u.pending_invitation_id || mutator.busy) return;
		const ok = await confirmAction({
			title: `Cancel ${u.display_name}'s invitation?`,
			body: 'They will not be able to sign in with it. You can invite them again later.',
			confirmLabel: 'Cancel invitation',
			cancelLabel: 'Keep invitation',
			danger: true
		});
		if (!ok) return;
		await run(
			() => api(fetch, `/api/admin/invitations/${u.pending_invitation_id}`, { method: 'DELETE' }),
			`${u.display_name}'s invitation was cancelled.`
		);
	}

	/** Someone who was invited but never got in can be deleted (for example a mistaken address). */
	function neverGotIn(u: User): boolean {
		return u.status === 'invited' && !u.last_active_at;
	}

	async function deleteInvitee(u: User) {
		if (mutator.busy) return;
		const ok = await confirmAction({
			title: `Delete ${u.display_name}?`,
			body: "They never accepted their invitation. Their account and invitations are deleted, and the address can be invited again. This can't be undone.",
			confirmLabel: 'Delete',
			cancelLabel: 'Keep them',
			danger: true
		});
		if (ok) await run(() => api(fetch, `/api/admin/users/${u.id}`, { method: 'DELETE' }), `${u.display_name} was deleted.`);
	}

	/** The freelancer access end date being edited, by user id. */
	let endDrafts: Record<string, string> = $state({});

	async function saveAccessEnd(u: User) {
		const access_ends_on = endDrafts[u.id];
		if (!access_ends_on || access_ends_on === u.access_ends_on) return;
		const result = await run(() => patch(u, { access_ends_on }), `${u.display_name}'s access end date was changed.`);
		if (result.status === 'ok') delete endDrafts[u.id];
	}

	/** The role being chosen for a person, by user id: applied with its own button, never on
	 *  every arrow key (arrowing through the list would grant each role in turn). */
	let roleDrafts: Record<string, string> = $state({});

	async function changeRole(u: User) {
		const role_id = roleDrafts[u.id];
		if (!role_id || role_id === u.role_id) return;
		const role = data.roles.find((r) => r.id === role_id)?.name ?? 'the new role';
		const result = await run(() => patch(u, { role_id }), `${u.display_name} is now ${role}.`);
		// Applied or refused: show the role they really have. A skip keeps the choice to retry.
		if (result.status !== 'skipped') delete roleDrafts[u.id];
	}
</script>

<svelte:head>
	<title>People · Xperienz</title>
</svelte:head>

<div class="head">
	<h1>People</h1>
	{#if data.canInvite}
		<a class="btn" href="/admin/people/invite">Invite someone</a>
	{/if}
</div>

<FormMessage {message} />

<div class="table">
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
						<span class="person">{u.display_name}</span>
						<span class="muted contact">{u.email ?? u.phone ?? ''}</span>
					</th>
					<td data-label="Side">{u.side === 'studio' ? 'Studio' : 'Client'}</td>
					<td data-label="Role">
						{#if u.side === 'studio' && data.roles.length > 0 && u.status !== 'deactivated'}
							<span class="end">
								<select
									class="field slim"
									aria-label={`Role for ${u.display_name}`}
									value={roleDrafts[u.id] ?? u.role_id ?? ''}
									disabled={!ready}
									onchange={(e) => (roleDrafts[u.id] = e.currentTarget.value)}
								>
									{#each data.roles as r (r.id)}
										<option value={r.id}>{r.name}</option>
									{/each}
								</select>
								{#if roleDrafts[u.id] && roleDrafts[u.id] !== u.role_id}
									<button
										type="button"
										class="btn secondary slim"
										aria-disabled={waiting}
										aria-label={`Change role for ${u.display_name}`}
										onclick={() => changeRole(u)}>Change role</button
									>
								{/if}
							</span>
						{:else}
							{u.role_name ?? 'Per project'}
						{/if}
					</td>
					<td data-label="Status">
						{status(u)}
						{#if u.pending_invitation_id && u.invitation_delivery_failed}
							<span class="delivery-failed">Delivery failed — Resend</span>
						{/if}
					</td>
					<td data-label="Last active">{u.last_active_at ? formatInstant(u.last_active_at) : 'Never'}</td>
					<td data-label="Access ends">
						{#if u.is_freelancer && u.access_ends_on && u.status !== 'deactivated'}
							<span class="end">
								<input
									class="field slim"
									type="date"
									aria-label={`Access end date for ${u.display_name}`}
									min={today}
									value={endDrafts[u.id] ?? u.access_ends_on}
									oninput={(e) => (endDrafts[u.id] = e.currentTarget.value)}
								/>
								{#if endDrafts[u.id] && endDrafts[u.id] !== u.access_ends_on}
									<button
										type="button"
										class="btn secondary slim"
										aria-disabled={waiting}
										aria-label={`Save access end date for ${u.display_name}`}
										onclick={() => saveAccessEnd(u)}>Save</button
									>
								{/if}
							</span>
						{:else}
							{u.access_ends_on ? formatDay(u.access_ends_on) : '—'}
						{/if}
					</td>
					<td class="actions">
						{#if canPreview && u.status === 'active' && !u.access_ended && u.id !== data.me.user_id}
							<button type="button" class="btn secondary slim" aria-disabled={waiting} aria-label="Preview as {u.display_name}" onclick={() => previewAs(u)}>Preview as</button>
						{/if}
						{#if u.pending_invitation_id}
							<button type="button" class="btn secondary slim" aria-disabled={waiting} aria-label="Resend invitation to {u.display_name}" onclick={() => resend(u)}>Resend</button>
							<button type="button" class="btn secondary slim" aria-disabled={waiting} aria-label="Cancel invitation for {u.display_name}" onclick={() => revoke(u)}>Cancel invitation</button>
						{/if}
						{#if neverGotIn(u)}
							<button type="button" class="btn secondary slim" aria-disabled={waiting} aria-label="Delete {u.display_name}" onclick={() => deleteInvitee(u)}>Delete</button>
						{/if}
						{#if u.status === 'active'}
							<button type="button" class="btn secondary slim" aria-disabled={waiting} aria-label="Deactivate {u.display_name}" onclick={() => deactivate(u)}>Deactivate</button>
						{:else if u.status === 'deactivated'}
							<button
								type="button"
								class="btn secondary slim"
								aria-disabled={waiting}
								aria-label="Reactivate {u.display_name}"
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

<style>
	.delivery-failed {
		display: block;
		color: var(--warning);
		font-size: 0.875em;
	}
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
	.table {
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		overflow: hidden;
	}
	table {
		width: 100%;
		border-collapse: collapse;
		table-layout: auto;
	}
	th,
	td {
		/* Short values never break inside a word ("Studi/o"); only names and emails wrap. */
		overflow-wrap: normal;
		padding: var(--space-3) var(--space-4);
		text-align: left;
		vertical-align: middle;
		border-bottom: 1px solid var(--border);
	}
	thead th {
		color: var(--text-2);
		font-weight: 500;
		font-size: 0.85rem;
		white-space: nowrap;
	}
	tbody tr:last-child th,
	tbody tr:last-child td {
		border-bottom: 0;
	}
	td {
		white-space: nowrap;
	}
	tbody th {
		color: var(--text-strong);
		font-weight: 600;
		/* Very long names wrap inside their cell instead of stretching the table. */
		max-width: 20rem;
		overflow-wrap: anywhere;
	}
	.contact {
		display: block;
		font-weight: 400;
		font-size: 0.85rem;
		overflow-wrap: anywhere;
	}
	.actions {
		text-align: right;
		white-space: nowrap;
	}
	.actions .btn + .btn {
		margin-left: var(--space-2);
	}
	.slim {
		min-height: 40px;
		padding: 0 var(--space-3);
		font-size: 0.9rem;
	}
	select.slim {
		min-width: 8rem;
	}
	.end {
		display: inline-flex;
		gap: var(--space-2);
		align-items: center;
	}
	/* Phones and narrow windows: each person becomes a card. */
	@media (max-width: 900px) {
		table,
		thead,
		tbody,
		tr,
		th,
		td {
			display: block;
		}
		thead {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip: rect(0 0 0 0);
		}
		tbody tr {
			padding: var(--space-3) var(--space-4);
			border-bottom: 1px solid var(--border);
		}
		th,
		td {
			border: 0;
			padding: var(--space-1) 0;
			max-width: none;
		}
		td[data-label]::before {
			content: attr(data-label);
			display: inline-block;
			min-width: 7.5rem;
			color: var(--text-2);
			font-size: 0.85rem;
		}
		.actions {
			text-align: left;
			white-space: normal;
			display: flex;
			flex-wrap: wrap;
			gap: var(--space-2);
			padding-top: var(--space-2);
		}
		.actions .btn + .btn {
			margin-left: 0;
		}
		.slim {
			min-height: 44px;
		}
	}
</style>
