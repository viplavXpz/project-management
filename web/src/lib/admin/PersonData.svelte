<script lang="ts">
	import type { components } from '$lib/api/schema';
	import { formatDay, formatInstant } from '$lib/format';
	import EraseDialog from './EraseDialog.svelte';
	import { exportHref } from './person-data';

	/**
	 * A person's data for an Admin (`users.manage`; Plan 8 H5): download everything held about
	 * them (an access request), and erase it (an erasure request).
	 */
	type Person = components['schemas']['PersonPrivacyView'];

	let { person, self, previewing }: { person: Person; self: boolean; previewing: boolean } = $props();

	let eraseOpen = $state(false);
	const mentioning = $derived(person.notes.filter((n) => n.mentions));
</script>

<section class="card" aria-labelledby="person-data-title">
	<h1 id="person-data-title">{person.display_name}</h1>
	<p class="muted">
		{person.side === 'client' ? 'Client' : 'Studio'} ·
		{#if person.erased_at}
			Data erased on {formatInstant(person.erased_at)}
		{:else}
			{person.status === 'deactivated' ? 'Deactivated' : person.status === 'invited' ? 'Invited' : 'Active'}
		{/if}
	</p>

	<h2>Access request</h2>
	<p>Everything the portal holds about them, as one file: profile, projects, invitations, sign-ins, comments, decisions, agreement notes that mention them, and their activity.</p>
	<p>
		<a class="btn secondary" href={exportHref(person.id)} download data-testid="download-person-data">Download their data</a>
	</p>

	<h2>Agreement notes that mention them</h2>
	{#if mentioning.length === 0}
		<p class="muted">None of the notes on their projects mention their name, email or phone.</p>
	{:else}
		<ul class="notes">
			{#each mentioning as n (n.id)}
				<li>
					<strong>{n.project_code}</strong> · agreed {formatDay(n.agreed_on)}
					{#if n.redacted}<span class="muted">(removed)</span>{/if}
					<span class="note">{n.note}</span>
				</li>
			{/each}
		</ul>
	{/if}

	<h2>Erasure request</h2>
	{#if person.erased_at}
		<p class="muted">This person's data has already been erased.</p>
	{:else if self}
		<p class="muted">You can't erase your own data. Ask another Admin.</p>
	{:else}
		<p>
			Their name, contact details and sign-ins are removed. You choose which agreement notes are
			removed too. Their comments and decisions stay, without their name.
		</p>
		<button
			type="button"
			class="btn danger"
			disabled={previewing}
			onclick={() => (eraseOpen = true)}
			data-testid="erase-person">Erase their data…</button
		>
		<EraseDialog bind:open={eraseOpen} {person} />
	{/if}
</section>

<style>
	h2 {
		margin-top: var(--space-5);
		font-size: 1.05rem;
	}
	.notes {
		display: grid;
		gap: var(--space-2);
		padding-left: var(--space-4);
	}
	.note {
		display: block;
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
</style>
