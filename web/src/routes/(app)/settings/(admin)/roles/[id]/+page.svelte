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
	import SaveBar from '$lib/ui/SaveBar.svelte';
	import { adminCapsGained, changedCaps } from '$lib/admin/roles';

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

	let justSaved = $state(false);
	const isNew = $derived(data.mode === 'new');
	/** What differs from the role as loaded: the name, the project access, each box. */
	const flips = $derived(changedCaps(data.initial.caps, caps));
	const dirty = $derived(name !== data.initial.name || (data.side === 'studio' && scope !== data.initial.scope) || flips.length > 0);
	const people = $derived(data.role?.member_count ?? 0);
	/** Admin-level rights being turned on: asked about before saving. */
	const gained = $derived(adminCapsGained(data.initial.caps, caps));
	const WARN = 'Admin-level right: gives access to Settings or to other people';
	const flagged = $derived(Object.fromEntries(adminCapsGained([], data.groups.flatMap((g) => g.caps.map((c) => c.key))).map((k) => [k, WARN])));
	const labelOf = (key: string) => data.groups.flatMap((g) => g.caps).find((c) => c.key === key)?.label ?? key;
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
		if (!isNew && gained.length > 0) {
			const ok = await confirmAction({
				title: 'Turn on rights that hand over the keys?',
				body: `${gained.map(labelOf).join(', ')} ${gained.length === 1 ? 'gives' : 'give'} people with this role access to Settings or to other people.${people > 0 ? ` ${people} ${people === 1 ? 'person has' : 'people have'} this role, and it applies at once.` : ''}`,
				confirmLabel: 'Turn them on'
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
		if (result.status === 'ok') justSaved = true;
	}
</script>

<svelte:head>
	<title>{heading} · Roles · Settings · Xperienz</title>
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
	{#if !isNew}
		<p class="reach" data-testid="role-people">{people} {people === 1 ? 'person has' : 'people have'} this role. Changes apply at once.</p>
	{/if}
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
	<CapabilityGroups groups={data.groups} bind:selected={caps} fixed={capsFixed} {flagged} changed={flips} />
	{#if !capsFixed && caps.length === 0}
		<p class="muted" data-testid="no-permissions">No permissions are ticked: people with this role will not be able to do anything.</p>
	{/if}

	{#if message}
		<FormMessage {message} />
	{/if}
	<!-- UX 4.3: a role where nothing can change has no Save bar, only the way back. -->
	{#if nothingToSave}
		<div class="buttons">
			<a class="btn quiet" href={`/settings/roles?side=${data.side}`}>Back to roles</a>
		</div>
	{:else}
		<SaveBar {dirty} busy={mutator.busy} saved={justSaved} label="Save role">
			<a class="btn quiet" href={`/settings/roles?side=${data.side}`}>Cancel</a>
		</SaveBar>
	{/if}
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
	.reach {
		margin: 0 0 var(--space-4);
		color: var(--text-strong);
	}
	.buttons {
		display: flex;
		gap: var(--space-3);
		margin-top: var(--space-5);
	}
</style>
