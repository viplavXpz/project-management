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

	// A sensible default role: the first one that is not the Admin role.
	$effect(() => {
		if (!roleId && data.roles.length > 0) {
			roleId = (data.roles.find((r) => !r.caps_fixed) ?? data.roles[0]).id;
		}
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
		{#each data.roles as r (r.id)}
			<option value={r.id}>{r.name}</option>
		{/each}
	</select>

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
