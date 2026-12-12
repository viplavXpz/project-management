<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { api } from '$lib/api/client';
	import { ROLE_MESSAGES } from '$lib/admin/errors';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import Field from '$lib/ui/Field.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Select from '$lib/ui/Select.svelte';
	import CapabilityGroups from '$lib/components/CapabilityGroups.svelte';
	import SettingsFoot from '$lib/sales/settings/SettingsFoot.svelte';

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
	/** The Admin role: nothing in it can change, so its Save says why it is grey. */
	const nothingToSave = $derived(!isNew && (data.role?.caps_fixed ?? false) && (data.role?.scope_fixed ?? false));
	const capsFixed = $derived(data.role?.caps_fixed ?? false);
	/** The API refuses a new name for the Admin role (`admin_role_fixed`), so Name is read-only there. */
	const nameFixed = $derived(!isNew && data.role?.builtin_key === 'admin');
	const scopeFixed = $derived(data.role?.scope_fixed ?? false);
	/** Sales rep and Sales lead: listed with the other roles, but fixed (the API refuses changes). */
	const isSales = $derived(data.role?.area === 'sales');
	const heading = $derived(
		isNew ? `New ${data.side} role` : isSales ? (data.role?.name ?? '') : `Edit role: ${data.role?.name ?? ''}`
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
				onOk: () => goto(`/settings/roles?side=${data.side}`, { invalidateAll: true })
			}
		);
		message = messageOf(result);
	}
</script>

<svelte:head>
	<title>{heading} · Xperienz</title>
</svelte:head>

<PageHeader title={heading} parent={{ label: 'Roles', href: `/settings/roles?side=${data.side}` }} />

{#if isSales}
	<p class="muted" data-testid="sales-role-note">
		This is a sales role. Its permissions are fixed and cannot be changed or copied. People with it see Sales only, not studio
		projects. Give it to someone in <a href="/settings/people">People</a>.
	</p>
	<p class="muted">{data.role?.member_count ?? 0} {data.role?.member_count === 1 ? 'person' : 'people'} hold it.</p>
	<div class="buttons">
		<a class="btn quiet" href={`/settings/roles?side=${data.side}`}>Back to roles</a>
	</div>
{:else}
<form onsubmit={save} novalidate>
	<div class="top ui-form">
		<Field label="Name" width="full" hint={nameFixed ? "The Admin role's name can't be changed." : 'Up to 80 characters.'}>
			{#snippet children(a)}<input class="input" type="text" bind:value={name} maxlength="80" required disabled={nameFixed} {...a.input} />{/snippet}
		</Field>

		{#if data.side === 'studio'}
			<Field label="Project access" width="full" hint={scopeFixed ? "A built-in role's project access can't be changed." : undefined}>
				{#snippet children(a)}
					<Select
						bind:value={scope}
						disabled={scopeFixed}
						options={[
							{ value: 'all', label: 'All projects' },
							{ value: 'assigned', label: 'Assigned projects only' }
						]}
						{...a.kit}
					/>
				{/snippet}
			</Field>
		{/if}
	</div>

	<h2 class="label">Permissions</h2>
	{#if capsFixed}
		<p class="muted" id="fixed-note" data-testid="builtin-fixed">The Admin role cannot be changed.</p>
		<p class="muted">The Admin role always has every studio permission.</p>
	{:else if data.side === 'client'}
		<p class="muted">
			Clients never see internal files, artists' names or other projects: those permissions are not
			offered here.
		</p>
	{/if}
	{#if data.side === 'studio'}
		<p class="muted" data-testid="share-role-note">
			"Share versions" lets a person share any version, share without QC with a written reason, and take a shared version back.
			Artists without it can still share their own versions when the project's setting says the artist shares.
			<a href="/help/sharing-and-qc">What the project setting allows</a>
		</p>
	{/if}
	<CapabilityGroups groups={data.groups} bind:selected={caps} fixed={capsFixed} />
	{#if !capsFixed && caps.length === 0}
		<p class="muted" data-testid="no-permissions">No permissions are ticked: people with this role will not be able to do anything.</p>
	{/if}

	{#if message}
		<FormMessage {message} />
	{/if}
	<SettingsFoot>
		<a class="btn quiet" href={`/settings/roles?side=${data.side}`}>Cancel</a>
		{#if nothingToSave}<span class="reason" id="role-save-why">Nothing in this role can be changed.</span>{/if}
		<button
			class="btn"
			type="submit"
			disabled={!ready}
			aria-disabled={mutator.busy || nothingToSave ? 'true' : undefined}
			aria-describedby={nothingToSave ? 'role-save-why' : undefined}
			onclick={(e) => {
				if (nothingToSave) e.preventDefault();
			}}>Save role</button
		>
	</SettingsFoot>
</form>
{/if}

<style>
	.top {
		margin-bottom: var(--space-6);
	}
	.top :global(.fld + .fld) {
		margin-top: 0;
	}
	.label {
		margin: 0 0 var(--space-2);
		font: var(--t-label);
		color: var(--text-2);
	}
	.buttons {
		display: flex;
		gap: var(--space-3);
		margin-top: var(--space-5);
	}
</style>
