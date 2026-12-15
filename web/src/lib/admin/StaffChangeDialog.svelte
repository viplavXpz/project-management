<script lang="ts">
	/**
	 * Make a freelancer a staff member (Google sign-in), or a staff member a freelancer (code
	 * sign-in, with an end date). One transaction on the server; the person is signed out now.
	 * A freelancer with no email cannot become staff: the dialog says so and has only Close.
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
	import {
		freelancerBody,
		freelancerRoles,
		freelancerTitle,
		noEmailText,
		staffBody,
		staffChangeReady,
		staffChangeRequest,
		staffRoles,
		staffTitle,
		type StaffChange
	} from './staff-change';

	type User = components['schemas']['AdminUserView'];
	type Role = components['schemas']['RoleView'];

	let {
		open = $bindable(false),
		person,
		kind,
		roles,
		within = () => true,
		ondone
	}: {
		open?: boolean;
		person: User | null;
		kind: StaffChange;
		roles: Role[];
		/** The viewer's own limit: nobody gives a role beyond their own. */
		within?: (roleId: string) => boolean;
		/** It worked: the person as the server now has them. */
		ondone?: (user: User, kind: StaffChange) => void;
	} = $props();

	let roleId = $state('');
	let endsOn = $state('');
	let message = $state('');
	const mutator = createMutator();
	const today = istToday();

	const offered = $derived(kind === 'staff' ? staffRoles(roles, within) : freelancerRoles(roles, within));
	const options = $derived(offered.map((r) => ({ value: r.id, label: r.name })));
	const noEmail = $derived(kind === 'staff' && !!person && !person.email);
	const ready = $derived(staffChangeReady(kind, roleId, endsOn));

	// Fresh each time it opens: a staff role starts at Artist, a freelancer's at Freelancer.
	$effect(() => {
		if (!open) return;
		untrack(() => {
			endsOn = '';
			message = '';
			const first = kind === 'staff' ? (offered.find((r) => r.builtin_key === 'artist') ?? offered[0]) : (offered.find((r) => r.builtin_key === 'freelancer') ?? offered[0]);
			roleId = first?.id ?? '';
		});
	});

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		message = '';
		if (!person) return;
		if (!ready) {
			message = !roleId ? 'Choose a role.' : 'Choose the day their access ends.';
			return;
		}
		const who = person;
		const { path, body } = staffChangeRequest(kind, who.id, roleId, endsOn);
		const result = await mutator.run<User>(() => postJson(fetch, path, body), {
			done: kind === 'staff' ? `${who.display_name} is now a staff member` : `${who.display_name} is now a freelancer`,
			onOk: (user) => {
				open = false;
				ondone?.(user ?? who, kind);
			}
		});
		message = messageOf(result);
	}
</script>

<Dialog bind:open title={person ? (kind === 'staff' ? staffTitle(person.display_name) : freelancerTitle(person.display_name)) : 'Change'} size="sm" dismissible={!mutator.busy}>
	{#if person}
		{#if noEmail}
			<p class="note" data-testid="staff-no-email">{noEmailText(person.display_name)}</p>
			<div class="ui-dialog__actions">
				<button type="button" class="btn" onclick={() => (open = false)}>Close</button>
			</div>
		{:else}
			<form class="ui-form" onsubmit={submit} novalidate>
				<p class="note" data-testid="staff-change-body">{kind === 'staff' ? staffBody(person.email ?? '') : freelancerBody}</p>
				<Field label="Role">
					{#snippet children(a)}<Select bind:value={roleId} {options} {...a.kit} />{/snippet}
				</Field>
				{#if kind === 'freelancer'}
					<Field label="Access ends" hint="Access stops at the end of that day, India time.">
						{#snippet children(a)}<DatePicker bind:value={endsOn} label="Access ends" min={today} {...a.kit} />{/snippet}
					</Field>
				{/if}
				<FormMessage {message} />
				<div class="ui-dialog__actions">
					<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
					<button type="submit" class="btn" aria-disabled={mutator.busy || !ready ? 'true' : undefined} data-testid="staff-change-save">
						{kind === 'staff' ? 'Make staff member' : 'Make freelancer'}
					</button>
				</div>
			</form>
		{/if}
	{/if}
</Dialog>

<style>
	.note {
		margin: 0 0 var(--space-3);
		color: var(--text);
	}
</style>
