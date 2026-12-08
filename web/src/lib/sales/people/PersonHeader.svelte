<script lang="ts">
	/**
	 * The person's details under the page title (design §7.2): the numbers (each with its menu),
	 * the email, and the fields that are edited in place. Owner: lane A.
	 */
	import InlineEdit from '$lib/ui/InlineEdit.svelte';
	import { personPatcher } from './api';
	import { PEOPLE_MESSAGES } from './messages';
	import PhoneMenu from './PhoneMenu.svelte';
	import type { PersonDetail } from './types';

	let { person }: { person: PersonDetail } = $props();

	const patcher = $derived(personPatcher(person.id, () => person.updated_at));
	const ref = $derived({
		id: person.id,
		name: person.name,
		company_name: person.company_name,
		do_not_contact: person.do_not_contact,
		whatsapp_opt_out: person.whatsapp_opt_out
	});

	const field = (name: string) => (value: string) => patcher.patch({ [name]: value });
</script>

<div class="head" data-testid="person-header">
	<div class="numbers" aria-label="Numbers">
		{#each person.phones as ph (ph.id)}
			<PhoneMenu person={ref} phone={{ id: ph.id, e164: ph.e164, is_main: ph.is_main, valid: ph.valid }} />
		{:else}
			<span class="none">No number yet</span>
		{/each}
		{#if person.email}
			<a class="mail" href="mailto:{person.email}">{person.email}</a>
		{/if}
	</div>

	{#if person.do_not_contact}<p class="flag" data-testid="dnc">Marked do not contact.</p>{/if}

	<dl class="fields">
		<div>
			<dt>Name</dt>
			<dd><InlineEdit as="text" label="Name" value={person.name} save={field('name')} messages={PEOPLE_MESSAGES} testid="edit-name" /></dd>
		</div>
		<div>
			<dt>Job title</dt>
			<dd>
				<InlineEdit as="text" label="Job title" value={person.job_title ?? ''} required={false} placeholder="Add a job title" save={field('job_title')} messages={PEOPLE_MESSAGES} testid="edit-job-title" />
			</dd>
		</div>
		<div>
			<dt>Email</dt>
			<dd>
				<InlineEdit as="text" label="Email" value={person.email ?? ''} required={false} placeholder="Add an email" save={field('email')} messages={PEOPLE_MESSAGES} testid="edit-email" />
			</dd>
		</div>
		<div>
			<dt>LinkedIn</dt>
			<dd>
				<InlineEdit as="text" label="LinkedIn link" value={person.linkedin_url ?? ''} required={false} placeholder="Add a link" save={field('linkedin_url')} messages={PEOPLE_MESSAGES} />
			</dd>
		</div>
		<div>
			<dt>Location</dt>
			<dd>
				<InlineEdit as="text" label="Location" value={person.location ?? ''} required={false} placeholder="Add a location" save={field('location')} messages={PEOPLE_MESSAGES} />
			</dd>
		</div>
		<div>
			<dt>Country</dt>
			<dd>
				<InlineEdit as="text" label="Country code" value={person.country ?? ''} required={false} placeholder="IN" maxlength={2} save={field('country')} messages={PEOPLE_MESSAGES} />
			</dd>
		</div>
	</dl>

	<fieldset class="optouts">
		<legend>Contact</legend>
		<label
			><input
				type="checkbox"
				checked={person.do_not_contact}
				onchange={(e) => void patcher.patch({ do_not_contact: e.currentTarget.checked })}
				data-testid="opt-dnc"
			/> Do not contact</label
		>
		<label
			><input
				type="checkbox"
				checked={person.whatsapp_opt_out}
				onchange={(e) => void patcher.patch({ whatsapp_opt_out: e.currentTarget.checked })}
			/> No WhatsApp</label
		>
		<label
			><input
				type="checkbox"
				checked={person.email_opt_out}
				onchange={(e) => void patcher.patch({ email_opt_out: e.currentTarget.checked })}
			/> No email</label
		>
	</fieldset>
</div>

<style>
	.head {
		display: grid;
		gap: var(--space-4);
		margin-bottom: var(--space-6);
		min-width: 0;
	}
	.numbers {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2) var(--space-5);
		align-items: center;
	}
	.mail {
		color: var(--text-strong);
		overflow-wrap: anywhere;
	}
	.none {
		color: var(--text-2);
	}
	.flag {
		margin: 0;
		color: var(--danger);
		font: var(--t-strong);
	}
	.fields {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(15rem, 1fr));
		gap: var(--space-3) var(--space-6);
		margin: 0;
	}
	.fields > div {
		min-width: 0;
	}
	dt {
		font: var(--t-label);
		color: var(--text-2);
	}
	dd {
		margin: 0;
		overflow-wrap: anywhere;
	}
	.optouts {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2) var(--space-5);
		margin: 0;
		padding: 0;
		border: 0;
	}
	.optouts legend {
		padding: 0;
		margin-bottom: var(--space-1);
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
