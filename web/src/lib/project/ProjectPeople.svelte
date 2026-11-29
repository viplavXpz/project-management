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

	$effect(() => {
		if (!roleId && people.roles.length > 0) {
			// Default: a client lead when offered (they can confirm plans), else the first role.
			roleId = (people.roles.find((r) => r.name === 'Client lead') ?? people.roles[0]).id;
		}
	});

	const STATUS: Record<string, string> = {
		active: 'Active',
		invited: 'Invited',
		expired: 'Invitation expired',
		withdrawn: 'Invitation withdrawn'
	};

	async function invite(event: SubmitEvent) {
		event.preventDefault();
		if (busy) return;
		message = '';
		const value = contact.trim();
		if (!name.trim()) {
			message = "Enter the person's name.";
			return;
		}
		const isEmail = value.includes('@');
		if (isEmail ? !/^[^\s@<>]+@[^\s@<>]+\.[^\s@<>]{2,}$/.test(value) : value.replace(/\D/g, '').length < 7) {
			message = 'Enter an email address, or a WhatsApp number with the country code.';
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
			toast(`Invitation sent to ${name.trim()}.`);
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

	async function withdraw(person: PeopleStudio['people'][number]) {
		const ok = await confirmAction({
			title: `Withdraw ${person.name}'s invitation?`,
			body: 'They will not be able to sign in with it. You can invite them again later.',
			confirmLabel: 'Withdraw invitation',
			danger: true
		});
		if (ok) {
			await run(
				() => sendJson(fetch, 'DELETE', `/api/admin/invitations/${person.invitation_id}`),
				`${person.name}'s invitation was withdrawn.`
			);
		}
	}

	async function remove(person: PeopleStudio['people'][number]) {
		const ok = await confirmAction({
			title: `Remove ${person.name} from this project?`,
			body: 'They lose access to this project straight away. You can invite them again later.',
			confirmLabel: 'Remove from project',
			danger: true
		});
		if (ok) {
			await run(
				() => sendJson(fetch, 'DELETE', `/api/projects/${projectId}/people/${person.user_id}`),
				`${person.name} was removed from the project.`
			);
		}
	}

	const studioPeople = $derived(studio ? (people as PeopleStudio).people : []);
	const clientPeople = $derived(studio ? [] : (people as PeopleClient).people);
	const hasLead = $derived(
		studio
			? studioPeople.some((p) => p.role_name === 'Client lead' && p.status !== 'withdrawn')
			: true
	);
</script>

<section class="card" aria-labelledby="people-h">
	<h2 id="people-h">{studio ? 'Client people on this project' : 'People on this project'}</h2>
	{#if studio && !hasLead}
		<p class="banner">Invite a client lead: they confirm the plan and decide date changes.</p>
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
							<span>{person.role_name}</span>
							<span class="chip status-{person.status}">{STATUS[person.status] ?? person.status}</span>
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
								<button
									type="button"
									class="btn secondary small"
									disabled={!ready || busy}
									aria-label="Withdraw invitation to {person.name}"
									onclick={() => withdraw(person)}>Withdraw</button
								>
							{/if}
							<button
								type="button"
								class="btn secondary small"
								disabled={!ready || busy}
								aria-label="Remove {person.name} from the project"
								onclick={() => remove(person)}>Remove</button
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
		<form onsubmit={invite} novalidate>
			<h3>Invite someone</h3>
			<div class="fields">
				<label>Name <input class="field" type="text" maxlength="200" bind:value={name} autocomplete="off" /></label>
				<label
					>Email or WhatsApp number
					<input
						class="field"
						type="text"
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
			<p class="hint">They sign in with a one-time code sent to that address or number. Invitations last 7 days.</p>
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
