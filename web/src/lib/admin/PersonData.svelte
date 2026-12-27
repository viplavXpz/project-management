<script lang="ts">
	import type { components } from '$lib/api/schema';
	import { formatDay, formatInstant } from '$lib/format';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import EraseDialog from './EraseDialog.svelte';
	import RedactNoteDialog from './RedactNoteDialog.svelte';
	import { exportHref } from './person-data';

	/**
	 * One person, for an Admin (`users.manage`; Plan 8 H5): who they are, download everything held
	 * about them, remove agreement notes that name them, and, last and apart, erase them. The
	 * sign-in lock is not here: it is an everyday fix and lives in the person's row on People.
	 */
	type Person = components['schemas']['PersonPrivacyView'];
	type Who = components['schemas']['AdminUserView'];

	let { person, who = null, self, previewing }: { person: Person; who?: Who | null; self: boolean; previewing: boolean } = $props();

	let eraseOpen = $state(false);
	const mentioning = $derived(person.notes.filter((n) => n.mentions));
	type Note = (typeof person.notes)[number];
	let redactOpen = $state(false);
	let redacting: Note | null = $state(null);

	function removeNote(n: Note) {
		redacting = n;
		redactOpen = true;
	}

	const stateText = $derived(person.erased_at ? `Data erased on ${formatInstant(person.erased_at)}` : { active: 'Active', invited: 'Invited, has not signed in', deactivated: 'Deactivated' }[person.status] ?? person.status);
	/** The lines that say which person this is: the same name can stand twice, so the email and role matter. */
	const facts = $derived(
		[
			{ k: 'Email', v: who?.email ?? '' },
			{ k: 'Phone', v: who?.phone ?? '' },
			{ k: 'Role', v: who?.role_name ?? (person.side === 'client' ? 'Per project' : '') },
			{ k: 'Last signed in', v: who ? (who.last_active_at ? formatInstant(who.last_active_at) : 'Has not signed in yet') : '' }
		].filter((f) => f.v)
	);
	/** The person, named in full where a button asks to be sure. */
	const identity = $derived([person.display_name, who?.email].filter(Boolean).join(', '));
</script>

<PageHeader
	title={person.display_name}
	parent={{ label: 'Staff', href: '/settings/people' }}
	meta={`${person.side === 'client' ? 'Client' : 'Studio'}, ${stateText.toLowerCase()}`}
/>

<div class="data">
	<section class="who" aria-label="Who this is" data-testid="person-who">
		<dl>
			<dt>Name</dt>
			<dd>{person.display_name}</dd>
			{#each facts as f (f.k)}
				<dt>{f.k}</dt>
				<dd>{f.v}</dd>
			{/each}
			<dt>Status</dt>
			<dd>{stateText}</dd>
		</dl>
	</section>

	<h2 class="label">Download everything we hold</h2>
	<p>Everything the portal holds about them, as one file: profile, projects, invitations, sign-ins, comments, decisions, agreement notes that mention them, and their activity.</p>
	<p>
		<a class="btn quiet" href={exportHref(person.id)} download data-testid="download-person-data">Download their data</a>
	</p>

	<h2 class="label">Agreement notes</h2>
	{#if person.notes.length === 0}
		<p class="muted">There are no agreement notes on their projects.</p>
	{:else}
		<p>
			{#if mentioning.length === 0}None of the notes on their projects mention their name, email or phone.{:else}{mentioning.length} of these notes mention them.{/if}
			Remove a note that holds their personal details, also after an erasure. The decision it explains stays.
		</p>
		<table class="notes data" data-testid="all-notes">
			<caption class="sr-only">Agreement notes on their projects</caption>
			<thead>
				<tr><th scope="col">Project</th><th scope="col">Agreed</th><th scope="col">Note</th><th scope="col"><span class="sr-only">Action</span></th></tr>
			</thead>
			<tbody>
				{#each person.notes as n (n.id)}
					<tr>
						<th scope="row">{n.project_code}</th>
						<td>{formatDay(n.agreed_on)}</td>
						<td class="note">{n.note}{#if n.mentions} <span class="tag">Mentions them</span>{/if}</td>
						<td class="act">
							{#if n.redacted}
								<span class="muted">Removed</span>
							{:else if !previewing}
								<button type="button" class="btn quiet small" aria-label="Remove the note on {n.project_code} agreed {formatDay(n.agreed_on)}" onclick={() => removeNote(n)} data-testid="remove-note">Remove this note…</button>
							{/if}
						</td>
					</tr>
				{/each}
			</tbody>
		</table>
		<RedactNoteDialog bind:open={redactOpen} personId={person.id} note={redacting} />
	{/if}

	<section class="erase" aria-labelledby="erase-h" data-testid="erase-box">
		<h2 id="erase-h" class="label">Erase this person</h2>
		{#if person.erased_at}
			<p class="muted">This person's data has already been erased.</p>
		{:else if self}
			<p class="muted">You can't erase your own data. Ask another Admin.</p>
		{:else}
			<p>
				This cannot be undone. Their name, contact details and sign-ins are removed. You choose which agreement notes are
				removed too. Their comments and decisions stay, without their name.
			</p>
			<p><strong>You are about to erase {identity}.</strong></p>
			<button type="button" class="btn danger" disabled={previewing} onclick={() => (eraseOpen = true)} data-testid="erase-person">Erase their data…</button>
			<EraseDialog bind:open={eraseOpen} {person} {identity} />
		{/if}
	</section>
</div>

<style>
	.data {
		max-width: var(--read);
	}
	.label {
		margin: var(--space-6) 0 var(--space-2);
		font: var(--t-head);
		color: var(--text-strong);
	}
	.data p {
		margin: 0 0 var(--space-3);
	}
	.who dl {
		display: grid;
		grid-template-columns: max-content 1fr;
		gap: var(--space-1) var(--space-4);
		margin: 0;
		padding: var(--space-3) var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
	}
	.who dt {
		color: var(--text-2);
	}
	.who dd {
		margin: 0;
		overflow-wrap: anywhere;
	}
	.notes {
		width: 100%;
		border-collapse: collapse;
	}
	.notes th,
	.notes td {
		padding: var(--space-2);
		text-align: left;
		vertical-align: top;
		border-bottom: 1px solid var(--border);
	}
	.notes .act {
		text-align: right;
		white-space: nowrap;
	}
	.note {
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	.tag {
		color: var(--warning);
	}
	.muted {
		color: var(--text-2);
	}
	/* Last, and apart: the one thing here that cannot be taken back. */
	.erase {
		margin-top: var(--space-8, var(--space-6));
		padding: var(--space-4);
		border: 2px solid var(--danger);
		border-radius: var(--radius-card);
	}
	.erase .label {
		margin-top: 0;
		color: var(--danger);
	}
	.erase p:last-child {
		margin-bottom: 0;
	}
	@media (max-width: 767px) {
		.notes thead {
			display: none;
		}
		/* One block per note: the project and its day on the first line, the note, then its button;
		   a line only between notes (UI audit 23 Dec, 62). */
		.notes,
		.notes tbody {
			display: block;
		}
		.notes tr {
			display: grid;
			grid-template-columns: auto minmax(0, 1fr);
			gap: var(--space-1) var(--space-3);
			padding: var(--space-3) 0;
			border-bottom: 1px solid var(--border);
		}
		.notes th,
		.notes td {
			padding: 0;
			border: 0;
		}
		.notes td:not(:nth-child(2)) {
			grid-column: 1 / -1;
		}
		.notes tbody td:nth-child(2) {
			color: var(--text-2);
		}
		.notes .act {
			padding-top: var(--space-1);
			text-align: left;
		}
		.data {
			padding-bottom: var(--page-bottom, 0px);
		}
	}
</style>
