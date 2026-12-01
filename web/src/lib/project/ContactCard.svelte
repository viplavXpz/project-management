<script lang="ts">
	/**
	 * "Your contact: Lena" with an "Email Lena" button, on the client's project page (Plan 6 S2).
	 * Owner decision (1 Dec 2026): a name and an email only, no WhatsApp. Nothing renders when the
	 * project has no contact, so the client never sees an empty block.
	 *
	 * Mount it once under the project heading: `<ContactCard contact={progress.contact} projectName={project.name} />`
	 */
	import { contactMailto, firstName } from './contact';
	import type { ClientContact } from './types';

	let { contact, projectName }: { contact: ClientContact | null | undefined; projectName: string } = $props();

	const mailto = $derived(contact ? contactMailto(contact, projectName) : null);
</script>

{#if contact}
	<section class="contact card" aria-label="Your contact" data-testid="contact-card">
		<p class="who">Your contact: <strong data-testid="contact-name">{contact.name}</strong></p>
		{#if mailto}
			<a class="btn secondary" href={mailto} data-testid="contact-email">Email {firstName(contact.name)}</a>
		{/if}
	</section>
{/if}

<style>
	.contact {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: 0.75rem;
	}
	.who {
		margin: 0;
		overflow-wrap: anywhere;
	}
	.btn {
		min-height: 44px;
		display: inline-flex;
		align-items: center;
	}
</style>
