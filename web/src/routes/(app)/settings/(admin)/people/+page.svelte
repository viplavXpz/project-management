<script lang="ts">
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import { replaceState, snapshot } from '$app/navigation';
	import { api } from '$lib/api/client';
	import { errorText } from '$lib/admin/errors';
	import { afterSentence, beforeSentence, type PeopleNotice } from '$lib/admin/people-notices';
	import { personRoleChoices, teamLinkFor } from '$lib/admin/person-roles';
	import { raiseSentence, raisesAccess } from '$lib/admin/roles';
	import { clearLockHref, isErased, lockClearedText } from '$lib/admin/person-data';
	import InviteDialog from '$lib/admin/InviteDialog.svelte';
	import StaffChangeDialog from '$lib/admin/StaffChangeDialog.svelte';
	import { staffChangeItems, staffNotice, type StaffChange } from '$lib/admin/staff-change';
	import type { components } from '$lib/api/schema';
	import { instantDay, istToday, rowDay } from '$lib/format';
	import { matches } from '$lib/studio/things';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import InlineEdit from '$lib/ui/InlineEdit.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { NETWORK_ERROR, createMutator, messageOf, type MutateOptions } from '$lib/ui/mutate.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import type { MenuEntry } from '$lib/ui/types';

	type User = components['schemas']['AdminUserView'];
	type Role = components['schemas']['RoleView'];

	let { data } = $props();

	let message = $state('');
	/** Set with "Move their leads first": the Sales team page, when the viewer may open it. */
	let teamLink = $state<string | null>(null);
	/** Said after a change that left projects without anyone to decide (the studio then records for them). */
	let notice = $state('');
	const mutator = createMutator();
	const canPreview = $derived(data.me.studio_caps.includes('preview_as.use'));
	const today = istToday();

	let inviting = $state(false);
	onMount(() => {
		if (page.url.searchParams.get('invite') && data.canInvite) {
			inviting = true;
			// The address goes back to the plain list: the dialog is not a page.
			const url = new URL(location.href);
			url.searchParams.delete('invite');
			replaceState(url, {});
		}
	});

	// Nobody manages someone whose role holds more than their own, nor gives a role beyond their
	// own (the API refuses both: role_exceeds_actor, preview_target_stronger). The same rule as
	// the API's: every permission of the role is one the viewer holds, and a role that reaches
	// all projects needs a viewer who does too. Without the roles list (no roles.manage) nothing
	// can be judged here, so nothing is hidden and the API's refusal explains.
	const myCaps = $derived(new Set(data.me.studio_caps));
	const myRole = $derived.by((): Role | null => {
		const me = data.users.find((u) => u.id === data.me.user_id);
		return data.roles.find((r) => r.id === me?.role_id) ?? null;
	});
	function within(roleId: string | null | undefined): boolean {
		const role = roleId ? data.roles.find((r) => r.id === roleId) : undefined;
		if (!role || role.side !== 'studio') return true;
		// A sales role's rights are not in the studio list: the API judges who may give it.
		if (role.area === 'sales') return true;
		if (role.project_scope === 'all' && myRole && myRole.project_scope !== 'all') return false;
		return role.caps.every((cap) => myCaps.has(cap));
	}
	/** Whether the viewer may manage this person at all (themself always: their own role is theirs). */
	const manageable = (u: User) => u.id === data.me.user_id || u.side !== 'studio' || within(u.role_id);
	/** The roles the viewer may give this person (their current role stays listed, to show it). */
	const roleOptions = (u: User) => personRoleChoices(data.roles, u, within);

	function status(u: User): string {
		if (isErased(u)) return 'Data erased';
		if (u.status === 'invited' && !u.pending_invitation_id) return 'Invitation cancelled';
		if (u.status === 'active' && u.access_ended) return 'Access ended';
		return { active: 'Active', invited: 'Invited', deactivated: 'Deactivated' }[u.status] ?? u.status;
	}

	/** "Last here today", "yesterday", "Tue 22 Dec"; "Has not signed in yet" for someone who has not been. */
	function lastHere(u: User): string {
		if (!u.last_active_at) return u.pending_invitation_id ? 'Invited, not signed in yet' : '\u2013';
		const day = instantDay(u.last_active_at);
		if (day === today) return 'Last here today';
		const yesterday = new Date(new Date(today).getTime() - 86_400_000).toISOString().slice(0, 10);
		return day === yesterday ? 'Last here yesterday' : `Last here ${rowDay(day, today)}`;
	}

	/** The line after the name: how to tell two people apart, and anything unusual. */
	function contact(u: User): string {
		const how = u.email ?? u.phone ?? '';
		const state = status(u);
		return state === 'Active' ? how : how ? `${how}, ${state.toLowerCase()}` : state;
	}

	// ---- freelancer to staff, and back: "Make a staff member…" / "Make a freelancer…" in the row's menu ----
	let changeFor = $state<User | null>(null);
	let changeKind = $state<StaffChange>('staff');
	let changeOpen = $state(false);
	/** After a freelancer became staff: what to tell them. It stays until dismissed. */
	let staffTold = $state('');
	function openChange(u: User, kind: StaffChange) {
		changeFor = u;
		changeKind = kind;
		changeOpen = true;
	}
	function changed(u: User, kind: StaffChange) {
		staffTold = kind === 'staff' && u.email ? staffNotice(u.display_name, u.email) : '';
	}

	/** Run an API call: its failure in plain language next to the list, or a toast and a reload. */
	async function run(
		call: () => Promise<Response>,
		done = '',
		{ confirmed = false, ...options }: { confirmed?: boolean } & MutateOptions<unknown> = {}
	) {
		message = '';
		teamLink = null;
		notice = '';
		const result = await mutator.run<{ notices?: PeopleNotice[] }>(call, {
			done,
			...options,
			onOk: (d) => {
				notice = afterSentence(d?.notices);
			}
		});
		message = messageOf(result, { confirmed });
		teamLink = teamLinkFor(result.status === 'error' ? result.code : null, data.me.sales_caps);
		return result;
	}

	function patch(u: User, body: Record<string, unknown>) {
		return api(fetch, `/api/admin/users/${u.id}`, {
			method: 'PATCH',
			headers: { 'content-type': 'application/json' },
			body: JSON.stringify(body)
		});
	}

	// ---- role: "Change role…" in the row's menu opens the choice; raising asks, lowering acts at once with Undo ----
	let roleFor = $state<User | null>(null);
	let roleOpen = $state(false);
	let picked = $state('');
	function openRole(u: User) {
		roleFor = u;
		picked = u.role_id ?? '';
		roleOpen = true;
	}
	/** Whether this person's role can be changed here (it is text for everyone else). */
	const roleChangeable = (u: User) => manageable(u) && u.side === 'studio' && data.roles.length > 0 && u.status !== 'deactivated';
	async function chooseRole() {
		const u = roleFor;
		if (!u || !picked || picked === u.role_id) return;
		// The dialog goes first: the confirmations below are dialogs of their own.
		roleOpen = false;
		await changeRole(u, picked);
	}

	// ---- role: raising asks, lowering acts at once with Undo (critique S13) ----
	/** Bumped to draw a person's role list afresh when the choice was not kept. */
	let redraw = $state<Record<string, number>>({});
	const again = (u: User) => (redraw[u.id] = (redraw[u.id] ?? 0) + 1);

	async function changeRole(u: User, roleId: string) {
		if (!roleId || roleId === u.role_id) return;
		const to = data.roles.find((r) => r.id === roleId);
		const from = data.roles.find((r) => r.id === u.role_id);
		if (!to) return;
		// Studio to sales takes their studio access and project places away: that cannot be undone here.
		const toSales = to.area === 'sales' && from?.area !== 'sales';
		if (toSales) {
			const ok = await confirmAction({
				title: `Make ${u.display_name} ${/^[aeiou]/i.test(to.name) ? 'an' : 'a'} ${to.name}?`,
				body: `${u.display_name} will see Sales only, not studio projects. Their project places and assigned work are removed, and they are signed out.`,
				confirmLabel: `Make ${to.name}`
			});
			if (!ok) return again(u);
		}
		if (raisesAccess(from, to)) {
			const ok = await confirmAction({
				title: `Make ${u.display_name} ${/^[aeiou]/i.test(to.name) ? 'an' : 'a'} ${to.name}?`,
				body: raiseSentence(u.display_name, to),
				confirmLabel: `Make ${to.name}`
			});
			if (!ok) return again(u);
		}
		const result = await run(() => patch(u, { role_id: roleId }), `${u.display_name} is now ${to.name}`, {
			confirmed: true,
			// Lowering can be taken back with the same call; raising was already asked.
			undo: to.area === 'sales' || from?.area === 'sales' || raisesAccess(from, to) || !u.role_id ? undefined : () => patch(u, { role_id: u.role_id! }),
			onSettled: (r) => {
				if (r.status !== 'ok') again(u);
			}
		});
		return result;
	}

	// ---- deactivate: at once with Undo, unless it leaves a project without a decider ----
	async function deactivate(u: User) {
		if (mutator.busy) return;
		const after = beforeSentence(u);
		// Someone who never signed in cannot be reactivated (the API refuses it), so Undo would
		// fail: that one asks first, like the rule that leaves a project without a decider.
		const reversible = !!u.last_active_at;
		if (after || !reversible) {
			const ok = await confirmAction({
				title: `Deactivate ${u.display_name}?`,
				body: reversible
					? "They are signed out straight away and can't sign in until you reactivate them. Their history stays."
					: "They have not signed in yet, so they cannot be reactivated. Their history stays.",
				after,
				confirmLabel: 'Deactivate',
				danger: true
			});
			if (ok) await run(() => patch(u, { status: 'deactivated' }), `${u.display_name} was deactivated`, { confirmed: true });
			return;
		}
		await run(() => patch(u, { status: 'deactivated' }), `${u.display_name} was deactivated`, {
			undo: () => patch(u, { status: 'active' })
		});
	}

	/** Gate P-2: forget the wrong sign-in codes on their email and phone (audited). */
	async function clearLock(u: User) {
		if (mutator.busy) return;
		await run(() => api(fetch, clearLockHref(u.id), { method: 'POST' }), '', {
			done: (d) => lockClearedText(u.display_name, (d as { cleared?: number } | null)?.cleared ?? 0),
			invalidate: false
		});
	}

	async function previewAs(u: User) {
		if (mutator.busy) return;
		message = '';
		try {
			const res = await api(fetch, `/api/admin/preview/${u.id}`, { method: 'POST' });
			if (res.status === 204) {
				// The session changed: reload so everything shows what they see.
				window.location.assign('/');
			} else {
				message = await errorText(res);
			}
		} catch {
			message = NETWORK_ERROR;
		}
	}

	async function resend(u: User) {
		if (!u.pending_invitation_id) return;
		await run(
			() => api(fetch, `/api/admin/invitations/${u.pending_invitation_id}/resend`, { method: 'POST' }),
			`Invitation sent to ${u.display_name} again`
		);
	}

	async function revoke(u: User) {
		if (!u.pending_invitation_id || mutator.busy) return;
		const ok = await confirmAction({
			title: `Cancel ${u.display_name}'s invitation?`,
			body: 'They will not be able to sign in with it. You can invite them again later.',
			confirmLabel: 'Cancel invitation',
			after: beforeSentence(u),
			cancelLabel: 'Keep invitation',
			danger: true
		});
		if (!ok) return;
		await run(
			() => api(fetch, `/api/admin/invitations/${u.pending_invitation_id}`, { method: 'DELETE' }),
			`${u.display_name}'s invitation was cancelled`,
			{ confirmed: true }
		);
	}

	/** Someone who was invited but never got in can be deleted (for example a mistaken address). */
	function neverGotIn(u: User): boolean {
		return u.status === 'invited' && !u.last_active_at;
	}

	async function deleteInvitee(u: User) {
		if (mutator.busy) return;
		const ok = await confirmAction({
			title: `Delete ${u.display_name}?`,
			body: "They never accepted their invitation. Their account and invitations are deleted, and the address can be invited again. This can't be undone.",
			after: beforeSentence(u),
			confirmLabel: 'Delete',
			cancelLabel: 'Keep them',
			danger: true
		});
		if (ok)
			await run(() => api(fetch, `/api/admin/users/${u.id}`, { method: 'DELETE' }), `${u.display_name} was deleted`, {
				confirmed: true
			});
	}

	/** The "..." of one person: rare things, and the ones that need a word first. */
	function menu(u: User): MenuEntry[] {
		const items: MenuEntry[] = [];
		if (roleChangeable(u)) items.push({ label: 'Change role…', onselect: () => openRole(u) });
		if (canPreview && u.status === 'active' && !u.access_ended && u.id !== data.me.user_id) {
			items.push({ label: 'Preview as', onselect: () => void previewAs(u) });
		}
		if (manageable(u)) items.push(...staffChangeItems(u, data.me, (kind) => openChange(u, kind)));
		if (u.pending_invitation_id) {
			items.push({ label: 'Resend invitation', onselect: () => void resend(u) });
			items.push({ label: 'Cancel invitation', danger: true, onselect: () => void revoke(u) });
		}
		if (!isErased(u) && u.status !== 'deactivated') {
			items.push({ label: 'Clear sign-in lock', onselect: () => void clearLock(u) });
		}
		items.push({ label: 'Details and personal data', href: `/settings/people/${u.id}/data` });
		if (u.status === 'deactivated' && !isErased(u)) {
			items.push({
				label: 'Reactivate',
				onselect: () =>
					void run(() => patch(u, { status: 'active' }), `${u.display_name} was reactivated`, {
						undo: () => patch(u, { status: 'deactivated' })
					})
			});
		}
		if (neverGotIn(u)) items.push({ label: 'Delete', danger: true, onselect: () => void deleteInvitee(u) });
		if (u.status === 'active') items.push({ label: 'Deactivate', danger: true, onselect: () => void deactivate(u) });
		return items;
	}

	/** From 8 people a search box and two filters find one by name, email, role or whether they have been in. */
	const SEARCH_FROM = 8;
	let query = $state('');
	let seen = $state('');
	let roleFilter = $state(page.url.searchParams.get('role') ?? '');
	// Review 5.1: Back to this list (from a person's page) brings the search and filters back with it.
	snapshot<{ query: string; seen: string; roleFilter: string }>({
		id: 'settings-people-search',
		capture: () => ({ query, seen, roleFilter }),
		restore: (v) => ({ query, seen, roleFilter } = v)
	});
	const searching = $derived(data.users.length > SEARCH_FROM || !!roleFilter);
	const cut = $derived(searching && (!!query.trim() || !!seen || !!roleFilter));
	const found = $derived(
		cut
			? data.users.filter(
					(u) =>
						(!query.trim() || matches(query, u.display_name, u.email)) &&
						(seen !== 'never' || !u.last_active_at) &&
						(!roleFilter || u.role_id === roleFilter)
				)
			: data.users
	);
	const roleFilterOptions = $derived([{ value: '', label: 'Any role' }, ...data.roles.map((r) => ({ value: r.id, label: r.name }))]);
	const studio = $derived(found.filter((u) => u.side === 'studio'));
	const clients = $derived(found.filter((u) => u.side !== 'studio'));
	const filtered = $derived(
		cut ? { note: `Showing ${found.length} of ${data.users.length}`, onclear: () => { query = ''; seen = ''; roleFilter = ''; } } : undefined
	);
	// UX 3.6: the "Send again" column only when some row has that button, so the contact has the room
	// (an email no longer breaks mid-word beside an empty column).
	const resendable = (u: User) => !!u.pending_invitation_id && manageable(u);
	const anyResend = $derived(data.users.some(resendable));
	const columns = $derived({ name: 'Name', detail: 'Contact', date: 'Last here', status: 'Role', ...(anyResend ? { action: '' } : {}), menu: true, statusWidth: '12rem', dateWidth: '11rem' });

	function accessEnd(u: User): boolean {
		return u.is_freelancer && !!u.access_ends_on && u.status !== 'deactivated' && manageable(u);
	}
</script>

<svelte:head>
	<title>Staff · Settings · Xperienz</title>
</svelte:head>

<PageHeader title="Staff">
	{#snippet side()}
		{#if data.canInvite}<button type="button" class="btn" onclick={() => (inviting = true)}>Invite</button>{/if}
	{/snippet}
</PageHeader>

<FormMessage {message} />
{#if message && teamLink}
	<p class="notice-link"><a href={teamLink} data-testid="team-link">Open Team</a></p>
{/if}
{#if notice}
	<p class="notice" role="status" data-testid="people-notice">{notice}</p>
{/if}
{#if staffTold}
	<p class="told" role="status" data-testid="staff-told">
		<span>{staffTold}</span>
		<button type="button" class="btn quiet" onclick={() => (staffTold = '')}>Dismiss</button>
	</p>
{/if}

{#snippet people(users: User[])}
	{#each users as u (u.id)}
		<ListRow name={u.display_name} href={`/settings/people/${u.id}/data`} action={!anyResend ? undefined : resendable(u) ? { label: 'Send again', name: `Send the invitation to ${u.display_name} again`, onclick: () => void resend(u) } : null} statusWidth="12rem" dateWidth="11rem" menu={manageable(u) ? menu(u) : []} testid="person-row">
			{#snippet detail()}
				<span class="contact">{contact(u)}</span>
				{#if !manageable(u)}
					<span class="above" data-testid="above-you">Their role has more access than yours.</span>
				{/if}
			{/snippet}
			{#snippet date()}
				{#if accessEnd(u)}
					<span class="endrow"><span class="ends">Access ends</span>
					<InlineEdit
						as="date"
						label={`Access end date for ${u.display_name}`}
						value={u.access_ends_on ?? ''}
						min={today}
						save={(access_ends_on) => patch(u, { access_ends_on })}
						done={(d) => `${u.display_name}'s access now ends ${rowDay(d)}`}
					/></span>
				{:else if u.access_ends_on}
					<span>Access ended {rowDay(u.access_ends_on)}</span>
				{:else}
					<span class:nothing={!u.last_active_at && !u.pending_invitation_id}>{lastHere(u)}</span>
				{/if}
			{/snippet}
			{#snippet status()}
				{#if u.role_id && u.role_name && data.roles.length > 0}
					<a class="role" href={`/settings/roles/${u.role_id}`}>{u.role_name}</a>
				{:else}
					<span class="role">{u.role_name ?? (u.side === 'studio' ? '' : 'Per project')}</span>
				{/if}
			{/snippet}
		</ListRow>
	{/each}
{/snippet}

{#if searching}
	<div class="search" role="search">
		<label>
			<span class="sr-only">Search people</span>
			<input class="input" type="search" placeholder="Search by name or email" autocomplete="off" bind:value={query} />
		</label>
		<div class="filter"><Select label="Show" bind:value={seen} options={[{ value: '', label: 'Everyone' }, { value: 'never', label: 'Has not signed in' }]} /></div>
		{#if data.roles.length > 0}<div class="filter"><Select label="Role" bind:value={roleFilter} options={roleFilterOptions} /></div>{/if}
	</div>
{/if}

<List label="Studio" count={studio.length} hideLabel={clients.length === 0} {columns} {filtered}>
	{@render people(studio)}
</List>

{#if clients.length > 0}
	<List label="At clients" count={clients.length} {columns}>
		{@render people(clients)}
	</List>
{/if}

<Dialog bind:open={roleOpen} title={roleFor ? `Change role of ${roleFor.display_name}` : 'Change role'} size="sm">
	{#if roleFor}
		<form
			class="ui-form"
			onsubmit={(e) => {
				e.preventDefault();
				void chooseRole();
			}}
			novalidate
		>
			<Field label={`Role for ${roleFor.display_name}`}>
				{#snippet children(a)}
					<Select bind:value={picked} options={roleOptions(roleFor!)} {...a.kit} />
				{/snippet}
			</Field>
			{#if picked === roleFor.role_id}<p class="reason" id="role-why">Choose a different role.</p>{/if}
			<div class="ui-dialog__actions">
				<button type="button" class="btn quiet" onclick={() => (roleOpen = false)}>Cancel</button>
				<button
					type="button"
					class="btn"
					aria-disabled={picked === roleFor.role_id ? 'true' : undefined}
					aria-describedby={picked === roleFor.role_id ? 'role-why' : undefined}
					onclick={() => void chooseRole()}>Change role</button
				>
			</div>
		</form>
	{/if}
</Dialog>

<StaffChangeDialog
	bind:open={changeOpen}
	person={changeFor}
	kind={changeKind}
	roles={data.roles}
	{within}
	staff={data.users.filter((u) => u.side === 'studio' && !u.is_freelancer && u.status === 'active' && data.roles.some((r) => r.id === u.role_id && r.side === 'studio' && r.builtin_key !== 'freelancer'))}
	ondone={changed}
/>

{#if data.canInvite}
	<InviteDialog bind:open={inviting} roles={data.roles} salesRoles={data.salesRoles} />
{/if}

<style>
	.notice {
		margin: 0 0 var(--space-4);
		color: var(--warning);
	}
	.told {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
		margin: 0 0 var(--space-4);
		color: var(--text-strong);
	}
	.notice-link {
		margin: 0 0 var(--space-4);
	}
	.contact {
		display: block;
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	.above {
		display: block;
		color: var(--text-2);
		font: var(--t-label);
		font-weight: 400;
	}
	.search {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2) var(--space-3);
		margin: 0 0 var(--space-4);
	}
	.search label {
		flex: 1 1 16rem;
	}
	/* UX 3.6: the search and both filters on one row where there is room. */
	.search .filter {
		flex: 0 1 13rem;
		min-width: 10rem;
	}
	/* The role is words, never cut: "Artist (limited)" wraps rather than ending in dots. */
	/* A compact target: 28, 36 on touch (review 4.4). */
	.role {
		display: inline-flex;
		align-items: center;
		min-height: var(--hit-s);
		overflow-wrap: anywhere;
		hyphens: manual;
	}
	/* "Access ends Tue 22 Dec" on one line, not the label far above a tall date button. */
	.endrow {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		column-gap: var(--space-1);
	}
	.endrow :global(.inline) {
		width: auto;
	}
	.endrow :global(.rest) {
		width: auto;
	}
	.ends {
		color: var(--text-2);
	}
	/* A dash for "never": on a phone it would only add an empty line, so every row has the same height. */
	@media (max-width: 767px) {
		.nothing {
			display: none;
		}
	}
</style>
