<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { api } from '$lib/api/client';
	import { ROLE_MESSAGES } from '$lib/admin/errors';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import CapabilityGroups from '$lib/components/CapabilityGroups.svelte';

	let { data } = $props();

	// The form is seeded once from the loaded role: the editor is only ever reached from the
	// list (a fresh component each time), so the initial values are the right ones.
	// svelte-ignore state_referenced_locally
	let name = $state(data.initial.name);
	// svelte-ignore state_referenced_locally
	let scope = $state(data.initial.scope);
	// svelte-ignore state_referenced_locally
	let caps = $state<string[]>([...data.initial.caps]);
	const mutator = createMutator();
	let message = $state('');
	// Disabled until interactive: a native submit would put what was typed into the URL.
	let ready = $state(false);
	onMount(() => (ready = true));

	const isNew = $derived(data.mode === 'new');
	const capsFixed = $derived(data.role?.caps_fixed ?? false);
	const scopeFixed = $derived(data.role?.scope_fixed ?? false);
	const heading = $derived(
		isNew ? `New ${data.side} role` : `Edit role: ${data.role?.name ?? ''}`
	);

	async function save(event: SubmitEvent) {
		event.preventDefault();
		message = '';
		// A role with no permissions is allowed, but rarely meant (STUDIO-7): say what it does first.
		if (!capsFixed && caps.length === 0) {
			const ok = await confirmAction({
				title: 'Save a role with no permissions?',
				body: 'People with this role will be able to sign in but will not be able to see or do anything. You can add permissions later.',
				confirmLabel: 'Save without permissions'
			});
			if (!ok) return;
		}
		const body: Record<string, unknown> = { name: name.trim() };
		if (!capsFixed) body.caps = caps;
		if (data.side === 'studio' && !scopeFixed) body.project_scope = scope;
		if (isNew) body.side = data.side;
		const result = await mutator.run(
			() =>
				api(fetch, isNew ? '/api/admin/roles' : `/api/admin/roles/${data.role?.id}`, {
					method: isNew ? 'POST' : 'PATCH',
					headers: { 'content-type': 'application/json' },
					body: JSON.stringify(body)
				}),
			{
				messages: ROLE_MESSAGES,
				done: isNew ? `${name.trim()} was created.` : 'Role saved.',
				invalidate: false,
				onOk: () => goto(`/admin/roles?side=${data.side}`, { invalidateAll: true })
			}
		);
		message = messageOf(result);
	}
</script>

<svelte:head>
	<title>{heading} · Xperienz</title>
</svelte:head>

<p><a href={`/admin/roles?side=${data.side}`}>← Roles</a></p>
<h1>{heading}</h1>

<form onsubmit={save} novalidate>
	<div class="card top">
		<label for="role-name">Name</label>
		<input id="role-name" class="field" type="text" bind:value={name} maxlength="80" required aria-describedby="role-name-help" />
		<p id="role-name-help" class="hint">Up to 80 characters.</p>

		{#if data.side === 'studio'}
			<label for="scope">Project access</label>
			<select id="scope" class="field" bind:value={scope} disabled={scopeFixed}>
				<option value="all">All projects</option>
				<option value="assigned">Assigned projects only</option>
			</select>
			{#if scopeFixed}
				<p class="muted small">A built-in role's project access can't be changed.</p>
			{/if}
		{/if}
	</div>

	<h2>Permissions</h2>
	{#if capsFixed}
		<p class="muted">The Admin role always has every studio permission.</p>
	{:else if data.side === 'client'}
		<p class="muted">
			Clients never see internal files, artists' names or other projects: those permissions are not
			offered here.
		</p>
	{/if}
	<CapabilityGroups groups={data.groups} bind:selected={caps} disabled={capsFixed} />
	{#if !capsFixed && caps.length === 0}
		<p class="muted" data-testid="no-permissions">No permissions are ticked: people with this role will not be able to do anything.</p>
	{/if}

	{#if message}
		<FormMessage {message} />
	{/if}
	<div class="buttons">
		<button class="btn" type="submit" disabled={!ready} aria-disabled={mutator.busy ? 'true' : undefined}>Save role</button>
		<a class="btn secondary" href={`/admin/roles?side=${data.side}`}>Cancel</a>
	</div>
</form>

<style>
	.top {
		display: grid;
		gap: var(--space-2);
		max-width: 32rem;
		margin-bottom: var(--space-5);
	}
	label {
		color: var(--text-strong);
		margin-top: var(--space-2);
	}
	h2 {
		font-size: 1.1rem;
	}
	.small {
		font-size: 0.85rem;
		margin: 0;
	}
	.buttons {
		display: flex;
		gap: var(--space-3);
		margin-top: var(--space-5);
	}
</style>
