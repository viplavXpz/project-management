<script lang="ts">
	/**
	 * Make a freelancer a staff member (Google sign-in), or a staff member a freelancer (code
	 * sign-in, with an end date). One transaction on the server; the person is signed out now.
	 * A freelancer with no email cannot become staff: the dialog says so and has only Close.
	 */
	import { untrack } from 'svelte';
	import { api, postJson } from '$lib/api/client';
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
		staff = [],
		ondone
	}: {
		open?: boolean;
		person: User | null;
		kind: StaffChange;
		roles: Role[];
		/** The viewer's own limit: nobody gives a role beyond their own. */
		within?: (roleId: string) => boolean;
		/** UX 12.3: the studio's staff, who can take over the projects a new freelancer leads. */
		staff?: { id: string; display_name: string }[];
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
	// UX 12.3: the projects the person leads (freelancers do not run projects), and who takes them.
	let led = $state<{ id: string; name: string }[] | null>(null);
	let handTo = $state('');
	const takers = $derived(staff.filter((u) => u.id !== person?.id).map((u) => ({ value: u.id, label: u.display_name })));
	const ready = $derived(staffChangeReady(kind, roleId, endsOn) && (kind === 'staff' || (led !== null && (led.length === 0 || !!handTo))));

	// Fresh each time it opens: a staff role starts at Artist, a freelancer's at Freelancer.
	$effect(() => {
		if (!open) return;
		untrack(() => {
			endsOn = '';
			message = '';
			handTo = '';
			led = null;
			if (kind === 'freelancer' && person) {
				const id = person.id;
				void api(fetch, `/api/admin/users/${encodeURIComponent(id)}/leads`)
					.then(async (r) => (r.ok ? ((await r.json()) as { id: string; name: string }[]) : []))
					.catch(() => [])
					.then((l) => {
						if (person?.id === id) led = l;
					});
			}
			const first = kind === 'staff' ? (offered.find((r) => r.builtin_key === 'artist') ?? offered[0]) : (offered.find((r) => r.builtin_key === 'freelancer') ?? offered[0]);
			roleId = first?.id ?? '';
		});
	});

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		message = '';
		if (!person) return;
		if (!ready) {
			message = !roleId
				? 'Choose a role.'
				: kind === 'freelancer' && !endsOn
					? 'Choose the day their access ends.'
					: led === null
						? 'Still checking which projects they lead. Try again in a moment.'
						: 'Choose who takes over their projects.';
			return;
		}
		const who = person;
		const req = staffChangeRequest(kind, who.id, roleId, endsOn);
		const { path } = req;
		const body = kind === 'freelancer' && led && led.length > 0 ? { ...req.body, hand_over_to: handTo } : req.body;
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
				<!-- UX 12.3: what the change does to their projects, not only to their sign-in. -->
				{#if kind === 'staff'}
					<p class="note" data-testid="staff-change-projects">They keep the milestones and tasks they have. As staff they can also run projects of their own.</p>
				{:else if led === null}
					<p class="note" role="status">Checking which projects they lead…</p>
				{:else if led.length === 0}
					<p class="note" data-testid="freelancer-projects">They lead no project. They keep the milestones and tasks they have, and see only the projects they work on.</p>
				{:else}
					<p class="note" data-testid="freelancer-projects">
						{person.display_name} leads {led.length === 1 ? '1 project' : `${led.length} projects`}: {led.map((x) => x.name).join(', ')}. Freelancers can't run
						projects, so choose who takes {led.length === 1 ? 'it' : 'them'} over. They become the client's contact.
					</p>
					<Field label="Who takes over">
						{#snippet children(a)}<Select bind:value={handTo} options={takers} placeholder="Choose a person" {...a.kit} />{/snippet}
					</Field>
				{/if}
				<Field label="Role">
					{#snippet children(a)}<Select bind:value={roleId} {options} {...a.kit} />{/snippet}
				</Field>
				{#if kind === 'freelancer'}
					<Field label="Access ends (required)" hint="Access stops at the end of that day, India time.">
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
