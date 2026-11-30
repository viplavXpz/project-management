<script lang="ts">
	import { onMount } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import { formatDay, istToday } from '$lib/format';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator, type MutateOptions } from '$lib/ui/mutate.svelte';
	import type { PeopleClient, PeopleStudio, ProjectPersonStudio } from './types';

	/**
	 * Who from the client side is on this project, and inviting more people. The studio sees
	 * contact details and can resend, withdraw and remove; a client lead sees names only.
	 */
	let {
		projectId,
		people,
		studio,
		decisionWaits = false,
		canRecord = false
	}: {
		projectId: string;
		people: PeopleStudio | PeopleClient;
		studio: boolean;
		/** A plan or a date-change request waits for the client's decision (studio view). */
		decisionWaits?: boolean;
		/** This person may record the client's decisions: "here" is then a place they can act (P-9). */
		canRecord?: boolean;
	} = $props();

	/** Said when nobody at the client can confirm (Plan 3B D8: information, never a refusal). */
	const NO_CONFIRMER = $derived(
		canRecord
			? 'Nobody at the client can confirm in the portal. You can still record their decisions here.'
			: 'Nobody at the client can confirm in the portal. A studio lead can record their decisions.'
	);

	let ready = $state(false);
	onMount(() => (ready = true));
	const mutator = useMutator();
	const waiting = $derived(mutator.busy ? 'true' : undefined);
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
		if (mutator.busy) return;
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
		const who = name.trim();
		const result = await mutator.run(
			() =>
				sendJson(fetch, 'POST', `/api/projects/${projectId}/invitations`, {
					display_name: who,
					...(isEmail ? { email: value } : { phone: value }),
					role_id: roleId
				}),
			{
				// A client lead's own invitations show on this list once the person signs in.
				done: studio ? `Invitation sent to ${who}.` : `Invitation sent to ${who}. They appear here once they sign in.`,
				onOk: () => {
					name = '';
					contact = '';
				}
			}
		);
		message = messageOf(result);
	}

	async function run(
		call: () => Promise<Response>,
		done: string,
		{ confirmed = false, ...options }: { confirmed?: boolean } & MutateOptions<unknown> = {}
	) {
		message = '';
		const result = await mutator.run(call, { done, ...options });
		message = messageOf(result, { confirmed });
		return result;
	}

	/** An invitation that is still open (or lapsed) can be cancelled; anyone else is removed. */
	const cancels = (person: PeopleStudio['people'][number]) =>
		person.status === 'invited' || person.status === 'expired';

	/**
	 * Taking this person off (or giving them a role that cannot confirm) leaves nobody at the
	 * client who can act on what waits, so the dialog says so. The API says who that is: its
	 * per-person `last_decider` flag counts everyone who can confirm the plan or decide a date
	 * change. It is allowed (owner answer 6); the studio then records the client's decisions.
	 */
	const lastConfirmer = (person: ProjectPersonStudio) =>
		decisionWaits && (person.last_decider ?? onlyConfirmer(person));

	/** Until the API sends the flag: the only person who can confirm the plan. */
	const confirmers = $derived(
		studio
			? (people as PeopleStudio).people.filter((p) => p.can_confirm && (p.status === 'active' || p.status === 'invited'))
			: []
	);
	const onlyConfirmer = (person: ProjectPersonStudio) =>
		confirmers.length === 1 && confirmers[0].user_id === person.user_id;

	async function remove(person: PeopleStudio['people'][number]) {
		if (mutator.busy) return;
		const cancel = cancels(person);
		const ok = await confirmAction({
			after: lastConfirmer(person) ? NO_CONFIRMER : undefined,
			title: cancel ? `Cancel ${person.name}'s invitation?` : `Remove ${person.name} from this project?`,
			body: cancel
				? 'Their invitation is withdrawn and they are taken off this project. You can invite them again later.'
				: person.status === 'active'
					? 'They lose access to this project straight away. You can invite them again later.'
					: 'They are taken off this project. You can invite them again later.',
			confirmLabel: cancel ? 'Cancel invitation' : 'Remove from project',
			cancelLabel: cancel ? 'Keep invitation' : 'Keep them',
			danger: true
		});
		if (ok) {
			await run(
				() => sendJson(fetch, 'DELETE', `/api/projects/${projectId}/people/${person.user_id}`),
				cancel ? `${person.name}'s invitation was cancelled.` : `${person.name} was removed from the project.`,
				{ confirmed: true }
			);
		}
	}

	/** The invitation's last day, in studio time (IST). */
	const expiresOn = (instant: string) => istToday(new Date(instant));

	/** The role being chosen for a person, by user id (applied with its own button). */
	let roleDrafts: Record<string, string> = $state({});

	async function changeRole(person: PeopleStudio['people'][number]) {
		const role_id = roleDrafts[person.user_id];
		if (!role_id || role_id === person.role_id) return;
		const next = people.roles.find((r) => r.id === role_id);
		const role = next?.name ?? 'the new role';
		if (lastConfirmer(person) && next && !next.can_confirm) {
			const ok = await confirmAction({
				title: `Make ${person.name} ${role}?`,
				body: `${role} can't confirm the plan or decide date changes.`,
				after: NO_CONFIRMER,
				confirmLabel: 'Change role',
				cancelLabel: 'Keep their role'
			});
			if (!ok) return;
		}
		// Applied or refused: show the role they really have. Its Change role button goes, so focus
		// goes to the role select. A skipped attempt keeps the choice (and its button) to retry.
		await run(
			() => sendJson(fetch, 'PATCH', `/api/projects/${projectId}/people/${person.user_id}`, { role_id }),
			`${person.name} is now ${role}.`,
			{
				fallback: () => roleSelects[person.user_id],
				onSettled: () => delete roleDrafts[person.user_id]
			}
		);
	}
	/** Each person's role select, by user id (where focus goes after a role change). */
	const roleSelects: Record<string, HTMLSelectElement> = $state({});

	const studioPeople = $derived(studio ? (people as PeopleStudio).people : []);
	const clientPeople = $derived(studio ? [] : (people as PeopleClient).people);
	const hasConfirmer = $derived(studio ? (people as PeopleStudio).has_confirmer : true);
</script>

<section class="card" aria-label={studio ? 'Client people on this project' : 'People on this project'}>
	<h2 id="people-h">{studio ? 'Client people on this project' : 'People on this project'}</h2>
	{#if studio && !hasConfirmer}
		<p class="banner" data-testid="no-confirmer">{NO_CONFIRMER}</p>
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
									bind:this={roleSelects[person.user_id]}
									value={roleDrafts[person.user_id] ?? person.role_id}
									disabled={!ready}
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
										disabled={!ready}
										aria-disabled={waiting}
										aria-label={`Change role for ${person.name}`}
										onclick={() => changeRole(person)}>Change role</button
									>
								{/if}
							{:else}
								<span>{person.role_name}</span>
							{/if}
							<span class="chip status-{person.status}">{STATUS[person.status] ?? person.status}</span>
							{#if person.invitation_id && person.invitation_delivery_failed}
								<span class="chip status-expired">Delivery failed: use Resend</span>
							{/if}
							{#if person.can_confirm && person.status !== 'withdrawn'}
								<span class="muted small">Can confirm</span>
							{/if}
							{#if person.status === 'invited' && person.invitation_expires_at}
								<span class="muted small">until {formatDay(expiresOn(person.invitation_expires_at))}</span>
							{/if}
						</div>
						<div class="actions">
							{#if person.invitation_id}
								<button
									type="button"
									class="btn secondary small"
									disabled={!ready}
									aria-disabled={waiting}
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
								disabled={!ready}
								aria-disabled={waiting}
								aria-label={cancels(person) ? `Cancel invitation for ${person.name}` : `Remove ${person.name} from the project`}
								onclick={() => remove(person)}>{cancels(person) ? 'Cancel invitation' : 'Remove'}</button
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
				They sign in with a one-time code sent to that address or number. Invitations last 7 days.{#if !studio}{' '}People you invite appear on this list once they sign in.{/if}
			</p>
			<FormMessage {message} />
			<p><button class="btn" type="submit" disabled={!ready} aria-disabled={waiting}>Send invitation</button></p>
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
