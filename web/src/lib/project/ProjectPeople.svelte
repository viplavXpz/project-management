<script lang="ts">
	import { onMount } from 'svelte';
	import { invalidateAll } from '$app/navigation';
	import { sendJson } from '$lib/api/client';
	import { errorText } from '$lib/admin/errors';
	import { formatDay } from '$lib/format';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import type { PeopleClient, PeopleStudio } from './types';

	/**
	 * Who from the client side is on this project, and inviting more people. The studio sees
	 * contact details and can resend, withdraw and remove; a client lead sees names only.
	 */
	let {
		projectId,
		people,
		studio
	}: { projectId: string; people: PeopleStudio | PeopleClient; studio: boolean } = $props();

	let ready = $state(false);
	onMount(() => (ready = true));
	let busy = $state(false);
	let message = $state('');
	let name = $state('');
	let contact = $state('');
	let roleId = $state('');
	let nameInput: HTMLInputElement | undefined = $state();
	let contactInput: HTMLInputElement | undefined = $state();

	$effect(() => {
		if (!roleId && people.roles.length > 0) {
			// Default: a role that can confirm plans when offered, else the first role.
			roleId = (people.roles.find((r) => r.can_confirm) ?? people.roles[0]).id;
		}
	});

	const STATUS: Record<string, string> = {
		active: 'Active',
		invited: 'Invited',
		expired: 'Invitation expired',
		withdrawn: 'Invitation cancelled'
	};

	async function invite(event: SubmitEvent) {
		event.preventDefault();
		if (busy) return;
		message = '';
		const value = contact.trim();
		if (!name.trim()) {
			message = "Enter the person's name.";
			nameInput?.focus();
			return;
		}
		const isEmail = value.includes('@');
		if (isEmail ? !/^[^\s@<>]+@[^\s@<>]+\.[^\s@<>]{2,}$/.test(value) : value.replace(/\D/g, '').length < 7) {
			message = 'Enter an email address, or a real WhatsApp number with the country code.';
			contactInput?.focus();
			return;
		}
		busy = true;
		const res = await sendJson(fetch, 'POST', `/api/projects/${projectId}/invitations`, {
			display_name: name.trim(),
			...(isEmail ? { email: value } : { phone: value }),
			role_id: roleId
		});
		busy = false;
		if (res.status === 201) {
			// A client lead's own invitations show on this list once the person signs in.
			toast(studio ? `Invitation sent to ${name.trim()}.` : `Invitation sent to ${name.trim()}. They appear here once they sign in.`);
			name = '';
			contact = '';
			await invalidateAll();
		} else {
			message = await errorText(res);
		}
	}

	async function run(call: () => Promise<Response>, done: string) {
		if (busy) return;
		busy = true;
		message = '';
		const res = await call();
		busy = false;
		if (res.ok) {
			toast(done);
			await invalidateAll();
		} else {
			message = await errorText(res);
		}
	}

	async function remove(person: PeopleStudio['people'][number]) {
		const active = person.status === 'active';
		const ok = await confirmAction({
			title: active ? `Remove ${person.name} from this project?` : `Cancel ${person.name}'s invitation?`,
			body: active
				? 'They lose access to this project straight away. You can invite them again later.'
				: 'Their invitation is withdrawn and they are taken off this project. You can invite them again later.',
			confirmLabel: active ? 'Remove from project' : 'Cancel invitation',
			cancelLabel: active ? 'Keep them' : 'Keep invitation',
			danger: true
		});
		if (ok) {
			await run(
				() => sendJson(fetch, 'DELETE', `/api/projects/${projectId}/people/${person.user_id}`),
				active ? `${person.name} was removed from the project.` : `${person.name}'s invitation was cancelled.`
			);
		}
	}

	/** The role being chosen for a person, by user id (applied with its own button). */
	let roleDrafts: Record<string, string> = $state({});

	async function changeRole(person: PeopleStudio['people'][number]) {
		const role_id = roleDrafts[person.user_id];
		if (!role_id || role_id === person.role_id) return;
		const role = people.roles.find((r) => r.id === role_id)?.name ?? 'the new role';
		await run(
			() => sendJson(fetch, 'PATCH', `/api/projects/${projectId}/people/${person.user_id}`, { role_id }),
			`${person.name} is now ${role}.`
		);
		// Applied or refused: show the role they really have.
		delete roleDrafts[person.user_id];
	}

	const studioPeople = $derived(studio ? (people as PeopleStudio).people : []);
	const clientPeople = $derived(studio ? [] : (people as PeopleClient).people);
	const hasConfirmer = $derived(studio ? (people as PeopleStudio).has_confirmer : true);
</script>

<section class="card" aria-label={studio ? 'Client people on this project' : 'People on this project'}>
	<h2 id="people-h">{studio ? 'Client people on this project' : 'People on this project'}</h2>
	{#if studio && !hasConfirmer}
		<p class="banner" data-testid="no-confirmer">
			<strong>No one at the client can confirm.</strong> Invite someone with a role that can confirm the plan
			(for example a client lead), or change the role of someone already here.
		</p>
	{/if}

	{#if studio}
		{#if studioPeople.length === 0}
			<p class="muted">Nobody from the client side yet.</p>
		{:else}
			<ul class="people">
				{#each studioPeople as person (person.user_id)}
					<li data-testid="project-person">
						<div class="who">
							<strong>{person.name}</strong>
							<span class="muted">{person.email ?? person.phone ?? ''}</span>
						</div>
						<div class="what">
							{#if person.status !== 'withdrawn' && people.roles.length > 0}
								<select
									class="field slim"
									aria-label={`Project role for ${person.name}`}
									value={roleDrafts[person.user_id] ?? person.role_id}
									disabled={!ready || busy}
									onchange={(e) => (roleDrafts[person.user_id] = e.currentTarget.value)}
								>
									{#each people.roles as role (role.id)}
										<option value={role.id}>{role.name}</option>
									{/each}
								</select>
								{#if roleDrafts[person.user_id] && roleDrafts[person.user_id] !== person.role_id}
									<button
										type="button"
										class="btn secondary small"
										disabled={!ready || busy}
										aria-label={`Change ${person.name}'s role`}
										onclick={() => changeRole(person)}>Change role</button
									>
								{/if}
							{:else}
								<span>{person.role_name}</span>
							{/if}
							<span class="chip status-{person.status}">{STATUS[person.status] ?? person.status}</span>
							{#if person.invitation_id && person.invitation_delivery_failed}
								<span class="chip status-expired">Delivery failed — Resend</span>
							{/if}
							{#if person.can_confirm && person.status !== 'withdrawn'}
								<span class="muted small">Can confirm</span>
							{/if}
							{#if person.status === 'invited' && person.invitation_expires_at}
								<span class="muted small">until {formatDay(person.invitation_expires_at.slice(0, 10))}</span>
							{/if}
						</div>
						<div class="actions">
							{#if person.invitation_id}
								<button
									type="button"
									class="btn secondary small"
									disabled={!ready || busy}
									aria-label="Resend invitation to {person.name}"
									onclick={() =>
										run(
											() => sendJson(fetch, 'POST', `/api/admin/invitations/${person.invitation_id}/resend`),
											`The invitation to ${person.name} was sent again.`
										)}>Resend</button
								>
							{/if}
							<button
								type="button"
								class="btn secondary small"
								disabled={!ready || busy}
								aria-label={person.status === 'active' ? `Remove ${person.name} from the project` : `Cancel the invitation to ${person.name}`}
								onclick={() => remove(person)}>{person.status === 'active' ? 'Remove' : 'Cancel invitation'}</button
							>
						</div>
					</li>
				{/each}
			</ul>
		{/if}
	{:else}
		<ul class="people">
			{#each clientPeople as person, i (i)}
				<li>
					<div class="who"><strong>{person.name}</strong></div>
					<div class="what">
						<span>{person.role_name}</span>
						<span class="chip status-{person.status}">{STATUS[person.status] ?? person.status}</span>
					</div>
				</li>
			{/each}
		</ul>
	{/if}

	{#if people.roles.length > 0}
		<form onsubmit={invite} oninput={() => (message = '')} novalidate>
			<h3>Invite someone</h3>
			<div class="fields">
				<label>Name <input class="field" type="text" maxlength="200" bind:this={nameInput} bind:value={name} autocomplete="off" /></label>
				<label
					>Email or WhatsApp number
					<input
						class="field"
						type="text"
						bind:this={contactInput}
						bind:value={contact}
						autocomplete="off"
						autocapitalize="off"
						spellcheck="false"
					/></label
				>
				<label
					>Role
					<select class="field" bind:value={roleId}>
						{#each people.roles as role (role.id)}
							<option value={role.id}>{role.name}</option>
						{/each}
					</select>
				</label>
			</div>
			<p class="hint">
				They sign in with a one-time code sent to that address or number. Invitations last 7 days.{#if !studio}
					People you invite appear on this list once they sign in.{/if}
			</p>
			<FormMessage {message} />
			<p><button class="btn" type="submit" disabled={!ready || busy}>Send invitation</button></p>
		</form>
	{/if}
</section>

<style>
	section {
		margin-top: var(--space-5);
	}
	.banner {
		border: 1px solid var(--client);
		color: var(--client);
		border-radius: var(--radius-input);
		padding: var(--space-3) var(--space-4);
	}
	.people {
		list-style: none;
		margin: 0 0 var(--space-4);
		padding: 0;
		display: grid;
		gap: var(--space-3);
	}
	.people li {
		display: grid;
		grid-template-columns: minmax(0, 1.4fr) minmax(0, 1fr) auto;
		gap: var(--space-3);
		align-items: center;
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
	}
	@media (max-width: 720px) {
		.people li {
			grid-template-columns: minmax(0, 1fr);
		}
	}
	.who,
	.what {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-1) var(--space-3);
		align-items: center;
	}
	.who {
		flex-direction: column;
		align-items: flex-start;
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.chip {
		font-size: 0.8rem;
		padding: 1px var(--space-3);
		border: 1px solid currentColor;
		border-radius: 999px;
	}
	.status-active {
		color: var(--success);
	}
	.status-invited {
		color: var(--client);
	}
	.status-expired,
	.status-withdrawn {
		color: var(--warning);
	}
	.small {
		font-size: 0.85rem;
	}
	.slim {
		min-height: 40px;
		padding: 0 var(--space-3);
		font-size: 0.9rem;
	}
	.fields {
		display: grid;
		gap: var(--space-3);
		grid-template-columns: repeat(auto-fit, minmax(12rem, 1fr));
	}
	label {
		display: grid;
		gap: var(--space-1);
		font-size: 0.85rem;
		color: var(--text-2);
	}
	h3 {
		font-size: 1rem;
	}
	p {
		margin: var(--space-2) 0;
	}
</style>
