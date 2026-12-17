<!--
	Everyone on the project, on the People page: the studio people working on it first, then the
	client's people (role, invitation, remove) with who the client sees as their contact, and
	inviting someone behind a button. Sections the reader may not see are not there.
-->
<script lang="ts">
	import { sendJson } from '$lib/api/client';
	import { istToday, rowDay } from '$lib/format';
	import { contactWarning } from '$lib/project/contact';
	import type { ContactView, PeopleStudio, ProjectPersonStudio, StudioProjectPerson } from '$lib/project/types';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import InlineEdit from '$lib/ui/InlineEdit.svelte';
	import OverflowMenu from '$lib/ui/OverflowMenu.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import Select from '$lib/ui/Select.svelte';
	import type { MenuEntry } from '$lib/ui/types';

	let {
		projectId,
		client,
		people,
		studioPeople,
		contact,
		decisionWaits,
		canRecord,
		ready,
		lead = null,
		me = '',
		dirty = $bindable(false)
	}: {
		projectId: string;
		/** The client company. */
		client: string;
		/** The client's people; null without the right to invite. */
		people: PeopleStudio | null;
		studioPeople: StudioProjectPerson[] | null;
		contact: ContactView | null;
		/** A plan or a date change waits for the client's decision. */
		decisionWaits: boolean;
		canRecord: boolean;
		ready: boolean;
		/** UX 10.9: who leads the project, for whoever does not see the studio list. */
		lead?: { user_id: string; name: string } | null;
		/** The reader. */
		me?: string;
		dirty?: boolean;
	} = $props();
	/** UX 10.7: what someone is on this project, after their role. */
	const tags = (p: StudioProjectPerson) =>
		[p.role_name, p.creator ? 'made this project' : '', p.contact ? 'the client’s contact' : ''].filter(Boolean).join(', ');
	const members = $derived((studioPeople ?? []).some((p) => !p.reaches_all));

	const mutator = useMutator();
	const NO_CONFIRMER = $derived(
		canRecord
			? 'Nobody at the client can confirm in the portal. You can still record their decisions here.'
			: 'Nobody at the client can confirm in the portal. A studio lead can record their decisions.'
	);

	let listMessage = $state('');
	let message = $state('');
	let name = $state('');
	let reach = $state('');
	let roleId = $state('');
	let nameInput = $state<HTMLInputElement>();
	let reachInput = $state<HTMLInputElement>();
	let inviting = $state(false);
	/** "Client lead can confirm and approve; Client viewer can only look" from the roles as they are named. */
	const roleHelp = $derived.by(() => {
		const roles = people?.roles ?? [];
		const can = roles.filter((r) => r.can_confirm).map((r) => r.name);
		const look = roles.filter((r) => !r.can_confirm).map((r) => r.name);
		const join = (l: string[]) => (l.length <= 1 ? (l[0] ?? '') : `${l.slice(0, -1).join(', ')} or ${l.at(-1)}`);
		return [can.length ? `${join(can)} can confirm and approve` : '', look.length ? `${join(look)} can only look` : ''].filter(Boolean).join('; ');
	});

	$effect(() => {
		dirty = name.trim() !== '' || reach.trim() !== '';
	});
	$effect(() => {
		// Default: a role that can confirm plans when offered, else the first role.
		if (!roleId && people?.roles.length) roleId = (people.roles.find((r) => r.can_confirm) ?? people.roles[0]).id;
	});

	async function invite(event: SubmitEvent) {
		event.preventDefault();
		if (mutator.busy) return;
		message = '';
		const value = reach.trim();
		if (!name.trim()) {
			message = "Enter the person's name.";
			nameInput?.focus();
			return;
		}
		const isEmail = value.includes('@');
		if (isEmail ? !/^[^\s@<>]+@[^\s@<>]+\.[^\s@<>]{2,}$/.test(value) : value.replace(/\D/g, '').length < 7) {
			message = 'Enter an email address, or a real WhatsApp number with the country code.';
			reachInput?.focus();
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
				done: `Invitation sent to ${who}. It lasts 7 days.`,
				onOk: () => {
					name = '';
					reach = '';
					inviting = false;
				}
			}
		);
		message = messageOf(result);
	}

	const cancels = (p: ProjectPersonStudio) => p.status === 'invited' || p.status === 'expired';
	/** Taking this person off (or a role that cannot confirm) leaves nobody at the client who can act. */
	const lastDecider = (p: ProjectPersonStudio) => decisionWaits && p.last_decider;

	async function run(call: () => Promise<Response>, done: string, confirmed = false) {
		listMessage = '';
		listMessage = messageOf(await mutator.run(call, { done }), { confirmed });
	}

	async function remove(p: ProjectPersonStudio) {
		if (mutator.busy) return;
		const cancel = cancels(p);
		const ok = await confirmAction({
			after: lastDecider(p) ? NO_CONFIRMER : undefined,
			title: cancel ? `Cancel ${p.name}'s invitation?` : `Remove ${p.name} from this project?`,
			body: cancel
				? 'Their invitation is withdrawn and they are taken off this project. You can invite them again later.'
				: p.status === 'active'
					? 'They lose access to this project straight away. You can invite them again later.'
					: 'They are taken off this project. You can invite them again later.',
			confirmLabel: cancel ? 'Cancel invitation' : 'Remove from project',
			cancelLabel: cancel ? 'Keep invitation' : 'Keep them',
			danger: true
		});
		if (ok) {
			await run(
				() => sendJson(fetch, 'DELETE', `/api/projects/${projectId}/people/${p.user_id}`),
				cancel ? `${p.name}'s invitation was cancelled.` : `${p.name} was removed from the project.`,
				true
			);
		}
	}

	async function changeRole(p: ProjectPersonStudio, role_id: string): Promise<Response | null> {
		const next = people?.roles.find((r) => r.id === role_id);
		if (lastDecider(p) && next && !next.can_confirm) {
			const ok = await confirmAction({
				title: `Make ${p.name} ${next.name}?`,
				body: `${next.name} can't confirm the plan or decide date changes.`,
				after: NO_CONFIRMER,
				confirmLabel: 'Change role',
				cancelLabel: 'Keep their role'
			});
			if (!ok) return null;
		}
		return sendJson(fetch, 'PATCH', `/api/projects/${projectId}/people/${p.user_id}`, { role_id });
	}

	const menuOf = (p: ProjectPersonStudio): MenuEntry[] => [
		...(p.invitation_id
			? [
					{
						label: 'Invite again',
						onselect: () =>
							void run(() => sendJson(fetch, 'POST', `/api/admin/invitations/${p.invitation_id}/resend`), `The invitation to ${p.name} was sent again.`)
					}
				]
			: []),
		{ label: cancels(p) ? 'Cancel invitation' : 'Remove from project', danger: true, onselect: () => void remove(p) }
	];

	function stateText(p: ProjectPersonStudio): string {
		if (p.invitation_id && p.invitation_delivery_failed) return 'The invitation did not arrive: invite again';
		if (p.status === 'invited') return p.invitation_expires_at ? `Invited, until ${rowDay(istToday(new Date(p.invitation_expires_at)))}` : 'Invited';
		if (p.status === 'expired') return 'Invitation ran out';
		if (p.status === 'withdrawn') return 'Invitation cancelled';
		return p.can_confirm ? 'Can confirm' : '';
	}

	async function removeStudio(p: StudioProjectPerson) {
		if (mutator.busy) return;
		const ok = await confirmAction({
			title: `Remove ${p.name} from this project?`,
			body: 'They lose access to this project straight away and are taken off its milestones and tasks. Assigning them work again gives access back.',
			confirmLabel: 'Remove from project',
			cancelLabel: 'Keep them',
			danger: true
		});
		if (ok) {
			await run(
				() => sendJson(fetch, 'DELETE', `/api/projects/${projectId}/studio-people/${p.user_id}`),
				`${p.name} was removed from the project.`,
				true
			);
		}
	}

	const warning = $derived(contact ? contactWarning(contact.contact, contact.client_sees) : '');
	const contactOptions = $derived((contact?.candidates ?? []).map((c) => ({ value: c.user_id, label: c.name })));
	const contactId = $derived(contact?.contact?.user_id ?? '');
</script>

{#if studioPeople}
	<section aria-labelledby="people-studio-h">
		<h2 id="people-studio-h">Studio people on this project</h2>
		{#if studioPeople.length === 0}
			<p class="small">Nobody is assigned work here yet.</p>
		{:else}
			<ul>
				{#each studioPeople as p (p.user_id)}
					<li data-testid="studio-person">
						<div class="who"><strong>{p.name}</strong><span class="small">{tags(p)}{#if p.is_freelancer && !/freelancer/i.test(p.role_name)}, freelancer{/if}</span></div>
						{#if !p.reaches_all}
							<OverflowMenu label="More for {p.name}" items={[{ label: 'Remove from project', danger: true, onselect: () => void removeStudio(p) }]} />
						{/if}
					</li>
				{/each}
			</ul>
		{/if}
		{#if members}<p class="small">Artists and freelancers lose access with their last work here.</p>{/if}
	</section>
{:else if lead}
	<section aria-labelledby="people-lead-h" data-testid="project-lead">
		<h2 id="people-lead-h">{lead.user_id === me ? 'You lead this project' : 'Your lead'}</h2>
		{#if lead.user_id !== me}<p><strong>{lead.name}</strong> leads this project. Ask them about the plan, the client and what to work on.</p>{/if}
	</section>
{/if}

{#if people}
	<section aria-labelledby="people-client-h">
		<h2 id="people-client-h">{client}</h2>
		{#if !people.has_confirmer}
			<p class="warn" data-testid="no-confirmer">{NO_CONFIRMER}</p>
		{/if}
		{#if people.people.length === 0}
			<p class="small">No client person yet. Invite a client lead so they can approve.</p>
		{:else}
			<ul>
				{#each people.people as p (p.user_id)}
					<li data-testid="project-person">
						<div class="who">
							<strong>{p.name}</strong>
							<span class="small">{p.email ?? p.phone ?? ''}</span>
							<span class="small" class:alert={p.invitation_delivery_failed || p.status === 'expired'}>{stateText(p)}</span>
						</div>
						<div class="role">
							{#if p.status !== 'withdrawn' && people.roles.length > 0}
								<InlineEdit
									as="person"
									label="Role of {p.name}"
									value={p.role_id}
									options={people.roles.some((r) => r.id === p.role_id)
										? people.roles.map((r) => ({ value: r.id, label: r.name }))
										: [{ value: p.role_id, label: p.role_name }, ...people.roles.map((r) => ({ value: r.id, label: r.name }))]}
									save={(id) => changeRole(p, id)}
									done={(id) => `${p.name} is now ${people?.roles.find((r) => r.id === id)?.name ?? 'in the new role'}.`}
								/>
							{:else}{p.role_name}{/if}
						</div>
						<OverflowMenu label="More for {p.name}" items={menuOf(p)} />
					</li>
				{/each}
			</ul>
		{/if}
		<FormMessage message={listMessage} />
		{#if people.roles.length > 0}
			<p><button type="button" class="btn quiet" data-guide="invite" disabled={!ready} onclick={() => (inviting = true)}>Invite someone</button></p>
		{/if}
	</section>
{:else}
	<FormMessage message={listMessage} />
{/if}

{#if contact}
	<section aria-labelledby="people-contact-h" data-testid="contact-setting">
		<h2 id="people-contact-h">Who should the client call or email?</h2>
		{#if contact.can_set && contact.candidates != null}
			<div class="line">
				<InlineEdit
					as="person"
					label="Client contact"
					required={false}
					value={contactId}
					options={contactOptions}
					placeholder="Choose a person"
					save={(id) => sendJson(fetch, 'PUT', `/api/projects/${projectId}/contact`, { user_id: id || null })}
					done={(id) => (id ? 'Client contact saved.' : 'Client contact cleared.')}
				/>
			</div>
		{:else}
			<p data-testid="contact-readonly">{contact.contact ? contact.contact.name : 'No contact set.'}</p>
		{/if}
		<!-- UX 10.7: one line, the true one: the warning when there is no contact, else what the client sees. -->
		{#if warning}<p class="small" data-testid="contact-warning">{warning}</p>
		{:else}<p class="small">The client sees this person's name and an email button.</p>{/if}
	</section>
{/if}

{#if people && people.roles.length > 0}
	<Dialog bind:open={inviting} title="Invite someone to {client}" size="sm">
		<form onsubmit={invite} oninput={() => (message = '')} aria-label="Invite someone" novalidate>
			<Field label="Name" width="full">
				{#snippet children(a)}<input class="input" type="text" maxlength="200" autocomplete="off" bind:value={name} bind:this={nameInput} {...a.input} />{/snippet}
			</Field>
			<Field label="Email or WhatsApp number" width="full">
				{#snippet children(a)}<input class="input" type="text" autocomplete="off" autocapitalize="off" spellcheck="false" bind:value={reach} bind:this={reachInput} {...a.input} />{/snippet}
			</Field>
			<Field label="Role" width="full" hint={roleHelp}>
				{#snippet children(a)}
					<Select bind:value={roleId} options={people.roles.map((r) => ({ value: r.id, label: r.name }))} onValueChange={() => (message = '')} {...a.kit} />
				{/snippet}
			</Field>
			<FormMessage {message} />
			<div class="ui-dialog__actions">
				<button type="button" class="btn quiet" onclick={() => (inviting = false)}>Cancel</button>
				<button class="btn" type="submit" aria-disabled={mutator.busy ? 'true' : undefined}>Send invitation</button>
			</div>
			<p class="small">We will send them a sign-in link, by email or WhatsApp. It lasts 7 days.</p>
		</form>
	</Dialog>
{/if}

<style>
	section {
		margin: 0 0 var(--space-6);
	}
	h2 {
		margin: 0 0 var(--space-2);
		font: var(--t-head);
		color: var(--text-strong);
	}
	p {
		margin: var(--space-1) 0;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		border-top: 1px solid var(--border);
	}
	li {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: var(--row);
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	.who {
		flex: 1;
		min-width: 0;
		display: grid;
	}
	strong {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.role {
		max-width: 8rem;
	}
	.small {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	/* One calm notice for the one real problem (nobody there can confirm); not orange text. */
	.warn {
		margin: var(--space-2) 0;
		padding: var(--space-2) var(--space-3);
		border-left: 3px solid var(--warning);
		background: var(--surface-2);
		color: var(--text);
	}
	.alert {
		color: var(--text);
		font-weight: 600;
	}
	.line {
		color: var(--text-strong);
	}
	form {
		display: grid;
		gap: var(--space-3);
	}
	/* The container owns the gap. */
	form :global(.fld + .fld) {
		margin: 0;
	}
	form p {
		margin: 0;
	}
</style>
