<script lang="ts">
	import type { components } from '$lib/api/schema';
	import { formatDay, formatInstant } from '$lib/format';
	import { sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import EraseDialog from './EraseDialog.svelte';
	import RedactNoteDialog from './RedactNoteDialog.svelte';
	import { clearLockHref, exportHref, lockClearedText } from './person-data';

	/**
	 * A person's data for an Admin (`users.manage`; Plan 8 H5): download everything held about
	 * them (an access request), and erase it (an erasure request).
	 */
	type Person = components['schemas']['PersonPrivacyView'];

	let { person, self, previewing }: { person: Person; self: boolean; previewing: boolean } = $props();

	let eraseOpen = $state(false);
	const mentioning = $derived(person.notes.filter((n) => n.mentions));
	type Note = (typeof person.notes)[number];
	let redactOpen = $state(false);
	let redacting: Note | null = $state(null);
	const mutator = useMutator();
	let lockMessage = $state('');

	function removeNote(n: Note) {
		redacting = n;
		redactOpen = true;
	}

	/** Gate P-2: forget the wrong sign-in codes on their email and phone. */
	async function clearLock() {
		if (mutator.busy) return;
		lockMessage = '';
		const result = await mutator.run<{ cleared: number }>(
			() => sendJson(fetch, 'POST', clearLockHref(person.id)),
			{ done: (d) => lockClearedText(person.display_name, d?.cleared ?? 0), invalidate: false }
		);
		lockMessage = messageOf(result);
	}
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

	{#if !person.erased_at}
		<h2>Sign-in lock</h2>
		<p>
			After 20 wrong codes in a day, sign-in from that browser pauses for a day. If they are locked
			out, clear it: their wrong codes are forgotten and they can sign in at once.
		</p>
		<button
			type="button"
			class="btn secondary"
			disabled={previewing}
			aria-disabled={mutator.busy ? 'true' : undefined}
			onclick={clearLock}
			data-testid="clear-sign-in-lock">Clear sign-in lock</button
		>
		<FormMessage message={lockMessage} />
	{/if}

	<h2>Remove one agreement note</h2>
	{#if person.notes.length === 0}
		<p class="muted">There are no agreement notes on their projects.</p>
	{:else}
		<p>
			Every agreement note on their projects. Remove a note that holds their personal details, also
			after an erasure. The decision it explains stays.
		</p>
		<ul class="notes" data-testid="all-notes">
			{#each person.notes as n (n.id)}
				<li>
					<strong>{n.project_code}</strong> · agreed {formatDay(n.agreed_on)}
					{#if n.redacted}
						<span class="muted">(removed)</span>
					{:else if !previewing}
						<button type="button" class="link-button" onclick={() => removeNote(n)} data-testid="remove-note"
							>Remove this note…</button
						>
					{/if}
					<span class="note">{n.note}</span>
				</li>
			{/each}
		</ul>
		<RedactNoteDialog bind:open={redactOpen} personId={person.id} note={redacting} />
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
