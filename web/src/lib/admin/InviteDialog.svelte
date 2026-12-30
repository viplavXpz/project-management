<script lang="ts">
	/**
	 * Invite someone to the studio: a dialog over the People list (no page change). The role starts
	 * as the last one used, or Artist (never Lead Artist); choosing Freelancer asks for the end date.
	 * The sales roles the inviter may give follow the studio roles, marked "Sales only": that
	 * person gets Sales and nothing of the studio. Client people are invited from their project.
	 */
	import { untrack } from 'svelte';
	import { postJson } from '$lib/api/client';
	import type { components } from '$lib/api/schema';
	import { istToday } from '$lib/format';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { INVITE_EMAIL_LABEL, INVITE_PHONE_HINT, INVITE_PHONE_LABEL, checkInviteContact } from '$lib/invite/contact';
	import { inviteRequest, inviteRoles, roleOptions } from './invite-roles';
	import { studioAreaRoles } from './person-roles';

	type Role = components['schemas']['RoleView'];
	type SalesRole = components['schemas']['SalesInviteRole'];

	let {
		open = $bindable(false),
		roles,
		salesRoles = []
	}: { open?: boolean; roles: Role[]; salesRoles?: SalesRole[] } = $props();

	const KEY = 'xp.invite.role';
	let name = $state('');
	let email = $state('');
	let phone = $state('');
	let emailError = $state('');
	let phoneError = $state('');
	let roleId = $state('');
	let endsOn = $state('');
	/** The API said this address can only join as a freelancer. */
	let mustFreelance = $state(false);
	let message = $state('');
	const mutator = createMutator();
	const today = istToday();

	const studioRoles = $derived(studioAreaRoles(roles));
	const picked = $derived(studioRoles.find((r) => r.id === roleId));
	/** A freelancer signs in with a code and has an end date. Only someone who must be one (an
	 *  email off the company domain) gets the narrowed list. */
	const roleChoice = $derived(inviteRoles(studioRoles, picked, mustFreelance));
	const freelancer = $derived(roleChoice.freelancer);
	const offered = $derived(roleChoice.offered);
	const options = $derived(roleOptions(offered, salesRoles, mustFreelance));
	/** A sales role: Sales only, signed in with Google, never a freelancer. */
	const sales = $derived(salesRoles.some((r) => r.id === roleId));

	function remembered(): string {
		try {
			return localStorage.getItem(KEY) ?? '';
		} catch {
			return '';
		}
	}

	function pick(list: Role[]): string {
		const last = [...list, ...salesRoles].find((r) => r.id === remembered());
		return (last ?? list.find((r) => r.builtin_key === 'artist') ?? list.find((r) => !r.caps_fixed && r.builtin_key !== 'lead') ?? list[0])?.id ?? '';
	}

	// Fresh each time it opens.
	$effect(() => {
		if (!open) return;
		untrack(() => {
			name = '';
			email = '';
			phone = '';
			emailError = '';
			phoneError = '';
			endsOn = '';
			mustFreelance = false;
			message = '';
			roleId = pick(studioRoles);
		});
	});

	// An email off the company domain narrows the roles: keep the choice valid.
	$effect(() => {
		if (offered.length > 0 && !options.some((o) => o.value === roleId)) {
			const free = offered.find((r) => r.builtin_key === 'freelancer');
			roleId = (mustFreelance ? (free ?? offered[0]) : (offered.find((r) => r.builtin_key === 'artist') ?? offered[0])).id;
		}
	});

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		message = '';
		const who = name.trim();
		const asSales = sales;
		const checked = checkInviteContact(email, asSales ? '' : phone);
		emailError = checked.emailError;
		phoneError = checked.phoneError;
		if (emailError || phoneError) return;
		const { path, body } = inviteRequest({
			name: who,
			email: checked.contact.email,
			phone: checked.contact.phone ?? '',
			roleId,
			sales: asSales,
			freelancer: freelancer && !asSales,
			endsOn
		});
		const result = await mutator.run(() => postJson(fetch, path, body), {
			done: `Invited ${who}. The invitation lasts 7 days`,
			messages: asSales
				? {
						workspace_email_required: 'Sales people sign in with Google: use their email on the company domain.',
						already_exists:
							'This person already has an account. Change their role in Settings > Staff.'
					}
				: {
						workspace_email_required:
							'That email is not on the company domain, so this person can only join as a freelancer. The role is now Freelancer: choose when their access ends.'
					},
			onSettled: (r) => {
				if (!asSales && r.status === 'error' && r.code === 'workspace_email_required') {
					mustFreelance = true;
					const free = studioRoles.find((x) => x.builtin_key === 'freelancer');
					if (free) roleId = free.id;
				}
			},
			onOk: () => {
				try {
					localStorage.setItem(KEY, roleId);
				} catch {
					// Remembering is a convenience.
				}
				open = false;
			}
		});
		message = messageOf(result);
	}
</script>

<Dialog bind:open title="Invite someone">
	<form class="ui-form" onsubmit={submit} novalidate>
		<Field label="Name">
			{#snippet children(a)}<input class="input" type="text" bind:value={name} autocomplete="off" required {...a.input} />{/snippet}
		</Field>
		<Field label={INVITE_EMAIL_LABEL} error={emailError || null}>
			{#snippet children(a)}
				<input
					class="input"
					type="text"
					inputmode="email"
					bind:value={email}
					oninput={() => (emailError = '')}
					autocomplete="off"
					autocapitalize="off"
					spellcheck="false"
					required
					{...a.input}
				/>
			{/snippet}
		</Field>
		{#if !sales}
			<Field label={INVITE_PHONE_LABEL} optional hint={INVITE_PHONE_HINT} error={phoneError || null}>
				{#snippet children(a)}
					<input
						class="input"
						type="text"
						inputmode="tel"
						bind:value={phone}
						oninput={() => (phoneError = '')}
						autocomplete="off"
						spellcheck="false"
						{...a.input}
					/>
				{/snippet}
			</Field>
		{/if}
		<Field label="Role">
			{#snippet children(a)}
				<Select
					bind:value={roleId}
					{options}
					{...a.kit}
				/>
			{/snippet}
		</Field>
		{#if sales}
			<p class="note" data-testid="sales-only-note">They will see Sales only, not studio projects. They sign in with Google.</p>
		{:else if freelancer}
			<Field label="Access ends on" hint="Access stops at the end of that day, India time.">
				{#snippet children(a)}<DatePicker bind:value={endsOn} label="Access ends on" min={today} {...a.kit} />{/snippet}
			</Field>
		{/if}
		<p class="note">Client people are invited from their project.</p>
		<FormMessage {message} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
			<button type="submit" class="btn" aria-disabled={mutator.busy ? 'true' : undefined}>Send invitation</button>
		</div>
	</form>
</Dialog>

<style>
	form :global(.fld + .fld) {
		margin-top: 0;
	}
	.note {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
</style>
