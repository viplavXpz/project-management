<script lang="ts">
	/**
	 * The client's people on the project. A new colleague can comment; approving and confirming
	 * dates needs a tick. Who this person just invited is shown for this visit to the tab: the
	 * server lists an invited colleague only once they signed in (a hidden invitation must look
	 * like a real one), and without the line people invite twice.
	 */
	import { INVITE_EMAIL_LABEL, INVITE_PHONE_HINT, INVITE_PHONE_LABEL, checkInviteContact } from '$lib/invite/contact';
	import { firstName } from '$lib/project/contact';
	import { onMount, tick } from 'svelte';
	import { page } from '$app/state';
	import { sendJson } from '$lib/api/client';
	import type { ClientProgress } from '$lib/home/types';
	import type { PeopleClient } from '$lib/project/types';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { PLUS } from '$lib/ui/icons';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import ProjectTabs from '$lib/project/ProjectTabs.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { keepDraft, readDraft } from '$lib/review/draft-store';
	import { mailTo, roleFor, roleWords } from './words';

	let { data }: {
		data: {
			id: string;
			head: import('$lib/project/head').ClientHead;
			name: string;
			userId: string;
			people: PeopleClient;
			contact: ClientProgress['contact'] | null;
			archived: boolean;
			previewing: boolean;
		};
	} = $props();

	const m = useMutator();
	let ready = $state(false);
	let adding = $state(false);
	let name = $state('');
	let contact = $state('');
	let phone = $state('');
	let decides = $state(false);
	let nameError = $state('');
	let contactError = $state('');
	let phoneError = $state('');
	let message = $state('');
	let nameInput: HTMLInputElement | undefined = $state();
	let contactInput: HTMLInputElement | undefined = $state();
	let phoneInput: HTMLInputElement | undefined = $state();
	let opener: HTMLButtonElement | undefined = $state();

	// Cleared with the other kept texts when the person signs out (draft-store).
	const key = $derived(`invited-${data.id}`);
	let sent = $state<string[]>([]);
	onMount(() => {
		ready = true;
		try {
			const kept: unknown = JSON.parse(readDraft(data.userId, key) || '[]');
			if (Array.isArray(kept)) sent = kept.filter((x) => typeof x === 'string');
		} catch {
			sent = [];
		}
	});

	const roles = $derived(data.people.roles);
	const plain = $derived(roleFor(roles, false));
	const deciding = $derived(roleFor(roles, true));
	/** The signed-in person's own row says "You" (the server's list has no id, so by name). */
	const myName = $derived<string>(page.data.me?.display_name ?? '');
	const initials = (n: string) =>
		n
			.trim()
			.split(/\s+/)
			.filter((_, i, all) => i === 0 || i === all.length - 1)
			.map((w) => [...w][0] ?? '')
			.join('')
			.toUpperCase();
	const pending = $derived(sent.filter((n) => !data.people.people.some((p) => p.name === n)));
	const email = $derived(mailTo(data.contact, `About ${data.name}`));
	const invitedWords = (status: string) =>
		status === 'invited' ? ', invited' : status === 'expired' ? ', the invitation ran out' : '';

	async function open() {
		adding = true;
		await tick();
		nameInput?.focus();
	}
	async function close() {
		adding = false;
		nameError = contactError = phoneError = message = '';
		await tick();
		opener?.focus();
	}

	async function invite(e: SubmitEvent) {
		e.preventDefault();
		if (m.busy) return;
		message = '';
		const who = name.trim();
		const checked = checkInviteContact(contact, phone);
		nameError = who ? '' : "Enter your colleague's name.";
		contactError = checked.emailError;
		phoneError = checked.phoneError;
		if (nameError) return nameInput?.focus();
		if (contactError) return contactInput?.focus();
		if (phoneError) return phoneInput?.focus();
		const role = (decides ? deciding : plain) ?? deciding;
		const r = await m.run(
			() =>
				sendJson(fetch, 'POST', `/api/projects/${data.id}/invitations`, {
					display_name: who,
					...checked.contact,
					role_id: role?.id
				}),
			{ fallback: () => opener }
		);
		if (r.status !== 'ok') {
			message = r.status === 'error' && !r.res ? 'Not sent. Check your connection and try again.' : messageOf(r);
			return;
		}
		sent = [...sent, who];
		keepDraft(data.userId, key, JSON.stringify(sent));
		name = contact = phone = '';
		decides = false;
		await close();
	}
</script>

<div class="page">
	<PageHeader title={data.head.title} parent={data.head.parent} meta={data.head.meta} />
	<ProjectTabs id={data.id} side="client" />
	<h2 class="sr-only">People</h2>
	<h3 class="group">At your company</h3>
	<!-- svelte-ignore a11y_no_redundant_roles -->
	<ul role="list" aria-label="People at your company on this project">
		{#each data.people.people as p, i (i)}
			<li data-testid="project-person">
				<span class="avatar" aria-hidden="true">{initials(p.name)}</span>
				<strong>{p.name}{#if p.name === myName}<em class="you">{' (You)'}</em>{/if}</strong>
				<span>{roleWords(p, data.people.members_send)}{invitedWords(p.status)}</span>
			</li>
		{/each}
		{#each pending as n, i (i)}
			<li data-testid="just-invited"><span class="avatar" aria-hidden="true">{initials(n)}</span><strong>{n}</strong><span>Invitation sent. It lasts 7 days.</span></li>
		{/each}
	</ul>
	{#if data.contact}
		<h3 class="group">At the studio</h3>
		<!-- svelte-ignore a11y_no_redundant_roles -->
		<ul role="list" aria-label="Your contact at the studio">
			<li>
				<span class="avatar" aria-hidden="true">{initials(data.contact.name)}</span>
				<strong>{data.contact.name}</strong>
				<span>Your contact at the studio</span>
				{#if email}<a href={email} aria-label="Email {firstName(data.contact.name)}">Email</a>{/if}
			</li>
		</ul>
	{/if}
	<p class="sr-only" role="status">{pending.length ? `Invitation sent to ${pending[pending.length - 1]}` : ''}</p>

	{#if !data.archived && !data.previewing && roles.length > 0}
		{#if adding}
			<form onsubmit={invite} novalidate aria-label="Add a colleague">
				<Field label="Name" error={nameError}>
					{#snippet children(a)}<input class="input" maxlength="200" autocomplete="off" bind:this={nameInput} bind:value={name} {...a.input} />{/snippet}
				</Field>
				<Field label={INVITE_EMAIL_LABEL} error={contactError}>
					{#snippet children(a)}<input
							class="input"
							inputmode="email"
							autocomplete="off"
							autocapitalize="off"
							spellcheck="false"
							bind:this={contactInput}
							bind:value={contact}
							{...a.input}
						/>{/snippet}
				</Field>
				<Field label={INVITE_PHONE_LABEL} optional hint={INVITE_PHONE_HINT} error={phoneError}>
					{#snippet children(a)}<input
							class="input"
							inputmode="tel"
							autocomplete="off"
							spellcheck="false"
							bind:this={phoneInput}
							bind:value={phone}
							{...a.input}
						/>{/snippet}
				</Field>
				{#if plain && deciding}
					<label class="tick"><input type="checkbox" bind:checked={decides} /> Can also approve, confirm dates and send everyone's comments</label>
				{:else}
					<p>They will be able to {deciding ? 'comment, send, approve and confirm dates' : data.people.members_send ? 'comment and send their own comments' : 'comment'}.</p>
				{/if}
				<FormMessage {message} />
				<div class="row">
					<button type="submit" class="btn" aria-disabled={m.busy ? 'true' : undefined}>{m.busy ? 'Sending' : 'Send invitation'}</button>
					<button type="button" class="btn text" onclick={close}>Cancel</button>
				</div>
			</form>
		{:else}
			<!-- The button first, what it does under it: above it, "They" read as the people listed (UI audit 23 Dec, 49). -->
			<button type="button" class="btn quiet" disabled={!ready} bind:this={opener} onclick={open} aria-describedby="add-help"><Icon path={PLUS} />Add a colleague</button>
			<p class="adds" id="add-help">
				A colleague you add gets an email with an invitation. They can comment{data.people.members_send ? ' and send their own comments' : ''}; you choose if they
				can also approve, confirm dates and send everyone's comments.
			</p>
		{/if}
	{/if}
</div>

<style>
	.page {
		max-width: 720px;
		margin: 0 auto;
	}
	ul {
		list-style: none;
		margin: 0 0 var(--space-5);
		padding: 0;
		border-top: 1px solid var(--border);
	}
	.group {
		margin: var(--space-4) 0 var(--space-1);
		font: var(--t-label);
		color: var(--text-2);
	}
	.adds {
		margin: var(--space-2) 0 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.you {
		font-style: normal;
		font-weight: 400;
		color: var(--text-2);
	}
	.avatar {
		grid-column: 1;
		grid-row: 1 / span 2;
		display: grid;
		place-items: center;
		width: 32px;
		height: 32px;
		border-radius: 50%;
		background: var(--surface-3);
		color: var(--text-strong);
		font: var(--t-tiny);
	}
	li {
		display: grid;
		grid-template-columns: 32px minmax(0, 1fr) auto;
		column-gap: var(--space-3);
		align-items: center;
		gap: 0 var(--space-4);
		min-height: var(--row);
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	strong {
		font: var(--t-strong);
		color: var(--text-strong);
		grid-column: 2;
	}
	li span:not(.avatar) {
		grid-column: 2;
	}
	li a {
		grid-column: 3;
		grid-row: 1 / span 2;
		display: inline-flex;
		align-items: center;
		min-height: var(--hit);
	}
	.tick {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: var(--hit);
		margin-top: var(--space-2);
		color: var(--text-strong);
		cursor: pointer;
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin-top: var(--space-3);
	}
	@media (max-width: 767px) {
		.row .btn:first-child {
			flex: 1 1 100%;
		}
	}
</style>
