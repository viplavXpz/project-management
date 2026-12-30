<!--
	People at the client, on the project page and on the Team tab: who the project invites, what
	each can do, whether they have signed in, who the client calls, and "Add a person" (today's
	invitation dialog). Nothing here without the right to invite: the page then does not mount it.

	Props:
	  projectId     the project
	  client        the client company's name
	  people        `data.projectPeople` (null without the right to invite)
	  contact       `data.contact`
	  decisionWaits a plan or a date change waits for the client's decision
	  canRecord     the reader may record the client's answer (said in the "nobody can confirm" line)
	  ready         the page has loaded (and it is not a preview): "Add a person" works
	  addLabel      the button's words (default "Add a person"; the Team tab says "Invite someone")
	  heading       the section's heading (default "People at {client}")
	  dirty         bindable: something is typed in the invitation
-->
<script lang="ts">
	import { sendJson } from '$lib/api/client';
	import { istToday, rowDay } from '$lib/format';
	import { INVITE_EMAIL_LABEL, INVITE_PHONE_HINT, INVITE_PHONE_LABEL, checkInviteContact } from '$lib/invite/contact';
	import { contactLine, contactWarning } from '$lib/project/contact';
	import type { ContactView, PeopleStudio, ProjectPersonStudio } from '$lib/project/types';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import InlineEdit from '$lib/ui/InlineEdit.svelte';
	import OverflowMenu from '$lib/ui/OverflowMenu.svelte';
	import { PLUS } from '$lib/ui/icons';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import Select from '$lib/ui/Select.svelte';
	import type { MenuEntry } from '$lib/ui/types';

	let {
		projectId,
		client,
		people,
		contact,
		decisionWaits,
		canRecord,
		ready,
		addLabel = 'Add a person',
		heading,
		dirty = $bindable(false)
	}: {
		projectId: string;
		client: string;
		people: PeopleStudio | null;
		contact: ContactView | null;
		decisionWaits: boolean;
		canRecord: boolean;
		ready: boolean;
		addLabel?: string;
		heading?: string;
		dirty?: boolean;
	} = $props();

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
	let phone = $state('');
	let roleId = $state('');
	let nameInput = $state<HTMLInputElement>();
	let reachInput = $state<HTMLInputElement>();
	let phoneInput = $state<HTMLInputElement>();
	let inviting = $state(false);
	/** "Client lead can confirm and approve; Client viewer can only look" from the roles as they are named. */
	const roleHelp = $derived.by(() => {
		const roles = people?.roles ?? [];
		const can = roles.filter((r) => r.can_confirm).map((r) => r.name);
		const look = roles.filter((r) => !r.can_confirm).map((r) => r.name);
		const join = (l: string[]) => (l.length <= 1 ? (l[0] ?? '') : `${l.slice(0, -1).join(', ')} or ${l.at(-1)}`);
		return [can.length ? `${join(can)} can confirm and approve` : '', look.length ? `${join(look)} can only look` : ''].filter(Boolean).join('; ');
	});

	// Closed with text typed in it (Cancel, Escape, outside): nothing is left to save.
	$effect(() => {
		if (!inviting) {
			name = '';
			reach = '';
			phone = '';
			message = '';
		}
	});
	$effect(() => {
		dirty = name.trim() !== '' || reach.trim() !== '' || phone.trim() !== '';
	});
	$effect(() => {
		// Default: a role that can confirm plans when offered, else the first role.
		if (!roleId && people?.roles.length) roleId = (people.roles.find((r) => r.can_confirm) ?? people.roles[0]).id;
	});

	/** Open the invitation dialog (the page's "Before the client sees it"). Nothing for someone who may not invite. */
	export function add() {
		if (!ready || !people || people.roles.length === 0) return;
		inviting = true;
	}

	async function invite(event: SubmitEvent) {
		event.preventDefault();
		if (mutator.busy) return;
		message = '';
		if (!name.trim()) {
			message = "Enter the person's name.";
			nameInput?.focus();
			return;
		}
		const checked = checkInviteContact(reach, phone);
		if (checked.emailError || checked.phoneError) {
			message = checked.emailError || checked.phoneError;
			(checked.emailError ? reachInput : phoneInput)?.focus();
			return;
		}
		const who = name.trim();
		const result = await mutator.run(
			() =>
				sendJson(fetch, 'POST', `/api/projects/${projectId}/invitations`, {
					display_name: who,
					...checked.contact,
					role_id: roleId
				}),
			{
				done: `Invitation sent to ${who}. It lasts 7 days.`,
				onOk: () => {
					name = '';
					reach = '';
					phone = '';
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

	const warning = $derived(contact ? contactWarning(contact.contact, contact.client_sees) : '');
	const contactOptions = $derived((contact?.candidates ?? []).map((c) => ({ value: c.user_id, label: c.name })));
	const contactId = $derived(contact?.contact?.user_id ?? '');
</script>

{#if people}
	<section aria-labelledby="people-client-h" data-testid="client-people-part">
		<div class="head">
			<h2 id="people-client-h">{heading ?? `People at ${client}`}</h2>
			{#if people.roles.length > 0}
				<button type="button" class="btn quiet small" data-guide="invite" disabled={!ready} onclick={() => (inviting = true)}><Icon path={PLUS} size={18} />{addLabel}</button>
			{/if}
		</div>
		{#if !people.has_confirmer}
			<p class="warn" data-testid="no-confirmer">{NO_CONFIRMER}</p>
		{/if}
		<!-- Round 4 (7.7): an empty list adds nothing to the warning above it, which is always there then. -->
		{#if people.people.length > 0}
			<ul>
				{#each people.people as p (p.user_id)}
					<li data-testid="project-person">
						<div class="who">
							<strong>{p.name}</strong>
							<span class="dim">{p.email ?? p.phone ?? ''}</span>
							<span class="dim" class:alert={p.invitation_delivery_failed || p.status === 'expired'}>{stateText(p)}</span>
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
	</section>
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
			<!-- Round 4 (7.7): with no contact, the warning below says it once. -->
			{#if contactLine(contact.contact)}<p data-testid="contact-readonly">{contactLine(contact.contact)}</p>{/if}
			<!-- 3.1: the contact leads the project, so only its Lead changes it. -->
			{#if !contact.can_set}<p class="dim" data-testid="contact-lead-only">Only the person who leads this project, an Admin or a Lead Artist changes this.</p>{/if}
		{/if}
		<!-- UX 10.7: one line, the true one: the warning when there is no contact, else what the client sees. -->
		{#if warning}<p class="dim" data-testid="contact-warning">{warning}</p>
		{:else}<p class="dim">The client sees this person's name and an email button.</p>{/if}
	</section>
{/if}

{#if people && people.roles.length > 0}
	<Dialog bind:open={inviting} title="Invite someone to {client}" size="sm">
		<form onsubmit={invite} oninput={() => (message = '')} aria-label="Invite someone" novalidate>
			<Field label="Name" width="full">
				{#snippet children(a)}<input class="input" type="text" maxlength="200" autocomplete="off" bind:value={name} bind:this={nameInput} {...a.input} />{/snippet}
			</Field>
			<Field label={INVITE_EMAIL_LABEL} width="full">
				{#snippet children(a)}<input class="input" type="text" inputmode="email" autocomplete="off" autocapitalize="off" spellcheck="false" bind:value={reach} bind:this={reachInput} {...a.input} />{/snippet}
			</Field>
			<Field label={INVITE_PHONE_LABEL} optional width="full" hint={INVITE_PHONE_HINT}>
				{#snippet children(a)}<input class="input" type="text" inputmode="tel" autocomplete="off" spellcheck="false" bind:value={phone} bind:this={phoneInput} {...a.input} />{/snippet}
			</Field>
			<Field label="Role" width="full" hint={roleHelp}>
				{#snippet children(a)}
					<Select bind:value={roleId} options={people.roles.map((r) => ({ value: r.id, label: r.name }))} onValueChange={() => (message = '')} {...a.kit} />
				{/snippet}
			</Field>
			<!-- Above the buttons, so the main one stays last and nothing runs under the sticky row (UI audit 23 Dec, no. 96). -->
			<p class="dim invite-note">We will email them a sign-in link. It lasts 7 days.</p>
			<FormMessage {message} />
			<div class="ui-dialog__actions">
				<button type="button" class="btn quiet" onclick={() => (inviting = false)}>Cancel</button>
				<button class="btn" type="submit" aria-disabled={mutator.busy ? 'true' : undefined}>Send invitation</button>
			</div>
		</form>
	</Dialog>
{/if}

<style>
	section {
		display: grid;
		gap: var(--space-3);
		min-width: 0;
		margin: 0 0 var(--space-6);
	}
	.head {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-3);
	}
	h2 {
		margin: 0;
		font: var(--t-head);
		color: var(--text-strong);
	}
	p {
		margin: 0;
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
	/* Name, how to reach them and where they stand, side by side where there is room. */
	.who {
		flex: 1;
		min-width: 0;
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(min(100%, 12rem), 1fr));
		align-items: baseline;
		gap: 0 var(--space-4);
		overflow-wrap: anywhere;
	}
	strong {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.role {
		max-width: 8rem;
	}
	.dim {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.invite-note {
		margin: var(--space-3) 0 0;
	}
	/* One calm notice for the one real problem (nobody there can confirm); not orange text. */
	.warn {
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
		max-width: 360px;
		color: var(--text-strong);
	}
	/* The contact is chosen from a list: drawn as a select, edge and arrow, like "Choose people"
	   in the plan, not as grey text (UI audit 23 Dec, 39). */
	.line :global(.ui-inline) {
		justify-content: space-between;
		gap: var(--space-2);
		width: 100%;
		padding: 0 14px;
		background: var(--surface-2);
		color: var(--text-strong);
		border: 1px solid var(--control-line);
		border-radius: var(--radius-input);
	}
	.line :global(.ui-inline.none) {
		color: var(--text-2);
	}
	.line :global(.ui-inline > span) {
		border-bottom: 0;
	}
	.line :global(.ui-inline::after) {
		content: '';
		flex: none;
		width: 7px;
		height: 7px;
		margin: -4px 2px 0 0;
		border-right: 1.5px solid var(--text-2);
		border-bottom: 1.5px solid var(--text-2);
		transform: rotate(45deg);
	}
	form {
		display: grid;
		gap: var(--space-3);
	}
	/* The container owns the gap. */
	form :global(.fld + .fld) {
		margin: 0;
	}
</style>
