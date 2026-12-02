<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { postJson } from '$lib/api/client';
	import { istToday } from '$lib/format';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';

	let { data } = $props();

	let name = $state('');
	let identifier = $state('');
	let roleId = $state('');
	let freelancer = $state(false);
	let endsOn = $state('');
	const mutator = createMutator();
	let message = $state('');
	// Disabled until interactive: a native submit would put what was typed into the URL.
	let ready = $state(false);
	onMount(() => (ready = true));

	// A freelancer signs in with a code, so the API only gives them a role limited to assigned
	// projects (never Admin or Lead): the list says so instead of offering roles it will refuse.
	const roles = $derived(
		freelancer ? data.roles.filter((r) => r.project_scope === 'assigned' && !r.caps_fixed) : data.roles
	);
	const picked = $derived(data.roles.find((r) => r.id === roleId));

	// A sensible default role: the first one that is not the Admin role (and, for a freelancer,
	// one they may hold).
	$effect(() => {
		if (roles.length > 0 && !roles.some((r) => r.id === roleId)) {
			roleId = (roles.find((r) => !r.caps_fixed) ?? roles[0]).id;
		}
	});

	// Staff sign in with Google, so a phone number or the built-in Freelancer role can only mean
	// a freelancer with an end date: the box is ticked for them (STUDIO-4, STUDIO-6).
	$effect(() => {
		const value = identifier.trim();
		if ((value && !value.includes('@')) || picked?.builtin_key === 'freelancer') freelancer = true;
	});

	// Access ends at the end of a studio (IST) day: today in India is the earliest choice.
	const today = istToday();

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		message = '';
		const value = identifier.trim();
		const contact = value.includes('@') ? { email: value } : { phone: value };
		const who = name.trim();
		const result = await mutator.run(
			() =>
				postJson(fetch, '/api/admin/invitations/studio', {
					display_name: who,
					...contact,
					role_id: roleId,
					is_freelancer: freelancer,
					...(freelancer && endsOn ? { access_ends_on: endsOn } : {})
				}),
			{
				done: `Invitation sent to ${who}.`,
				messages: {
					workspace_email_required:
						'That email is not on the company domain, so this person can only join as a freelancer. The freelancer box is ticked: choose when their access ends.'
				},
				onSettled: (r) => {
					if (r.status === 'error' && r.code === 'workspace_email_required') freelancer = true;
				},
				invalidate: false,
				onOk: () => goto('/admin/people', { invalidateAll: true })
			}
		);
		message = messageOf(result);
	}
</script>

<svelte:head>
	<title>Invite someone · Xperienz</title>
</svelte:head>

<p><a href="/admin/people">← People</a></p>
<h1>Invite someone</h1>
<p class="muted">
	Studio team members sign in with their company Google account. Freelancers sign in with a code.
</p>

<form class="card" onsubmit={submit} novalidate>
	<label for="name">Name</label>
	<input id="name" class="field" type="text" bind:value={name} required autocomplete="off" />

	<label for="identifier">Email or WhatsApp number</label>
	<input
		id="identifier"
		class="field"
		type="text"
		bind:value={identifier}
		required
		autocomplete="off"
		autocapitalize="off"
		spellcheck="false"
	/>

	<label for="role">Role</label>
	<select id="role" class="field" bind:value={roleId}>
		{#each roles as r (r.id)}
			<option value={r.id}>{r.name}</option>
		{/each}
	</select>
	{#if freelancer}
		<p class="muted small">Freelancers only get roles limited to the projects they are assigned to.</p>
	{/if}

	<label class="check">
		<input type="checkbox" bind:checked={freelancer} />
		<span>Freelancer with an access end date</span>
	</label>

	{#if freelancer}
		<label for="ends">Access ends on</label>
		<input id="ends" class="field" type="date" min={today} bind:value={endsOn} required />
		<p class="muted small">Access stops automatically at the end of that day (India time).</p>
	{/if}

	<FormMessage {message} />
	<button class="btn" type="submit" disabled={!ready} aria-disabled={mutator.busy ? 'true' : undefined}>Send invitation</button>
</form>

<style>
	form {
		max-width: 32rem;
		display: grid;
		gap: var(--space-2);
	}
	label {
		color: var(--text-strong);
		margin-top: var(--space-2);
	}
	.check {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: 44px;
		cursor: pointer;
	}
	.check input {
		width: 20px;
		height: 20px;
		accent-color: var(--accent);
	}
	.small {
		font-size: 0.85rem;
		margin: 0;
	}
	button {
		margin-top: var(--space-4);
		justify-self: start;
	}
</style>
