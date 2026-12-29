<script lang="ts">
	/**
	 * Who a meeting's invitation goes to, each with their address (the owner, 27 Dec): the client
	 * (always invited, never removed), the organizer first, the colleagues ticked, and any extra
	 * guests. Used by Book meeting and by Edit guests on the meeting line.
	 *
	 * When `editable`, the rep may correct the client's address ("Change email": the correction is
	 * saved to the lead by the server), add anyone by address, and remove an extra guest. The parent
	 * holds the state (`correction`, `changing`, `extras`, `draft`) so it can send it and check a
	 * guest still typed in the box before Book or Save.
	 */
	import Field from '$lib/ui/Field.svelte';
	import { EMAIL_CORRECTION_HINT, addGuest, guestHead, removeGuest, type Guest } from './book-meeting';

	let {
		guests,
		editable = true,
		canChange = false,
		correctionError = null,
		organizer = null,
		mine = true,
		correction = $bindable(''),
		changing = $bindable(false),
		extras = $bindable<string[]>([]),
		draft = $bindable(''),
		addError = $bindable<string | null>(null),
		testid = 'meeting-guests'
	}: {
		/** The guests as they will be invited (`guestsBefore`). */
		guests: Guest[];
		/** The rep may change them (false: a plain list, as on the result view). */
		editable?: boolean;
		/** The client has an address on file that the rep may correct. */
		canChange?: boolean;
		correctionError?: string | null;
		/** The organizer's own address: never added as a guest. */
		organizer?: string | null;
		/** The caller is the organizer. */
		mine?: boolean;
		correction?: string;
		changing?: boolean;
		extras?: string[];
		/** The address typed in the Add guest box, not yet added. */
		draft?: string;
		addError?: string | null;
		testid?: string;
	} = $props();

	const invited = $derived(guests.filter((g) => g.role !== 'guest').map((g) => g.email));

	function add() {
		const r = addGuest(extras, draft, { organizer, invited });
		addError = r.error;
		if (!r.error) {
			extras = r.extras;
			draft = '';
		}
	}

	function onkey(e: KeyboardEvent) {
		// Enter adds the guest; it never books the meeting.
		if (e.key === 'Enter') {
			e.preventDefault();
			add();
		}
	}

	function keepOnFile() {
		changing = false;
		correction = '';
	}
</script>

<div class="guests" data-testid={testid}>
	<span class="copy-label">Guests</span>
	<ul>
		{#each guests as g, i (i)}
			{@const line = guestHead(g, mine)}
			<li class:missing={g.role === 'client' && !g.email}>
				<span class="who">
					{#if line.mail}<span>{line.head},</span> <span class="mail">{line.mail}</span>{:else}{line.head}{/if}
				</span>
				{#if editable && g.role === 'client' && canChange && !changing}
					<button type="button" class="btn text" onclick={() => (changing = true)} data-testid="meeting-client-change">Change email</button>
				{/if}
				{#if editable && g.role === 'guest' && g.email}
					{@const email = g.email}
					<button type="button" class="btn text" aria-label={`Remove ${email}`} onclick={() => (extras = removeGuest(extras, email))} data-testid="meeting-guest-remove">Remove</button>
				{/if}
			</li>
		{/each}
	</ul>
	{#if editable && changing}
		<div class="change">
			<Field label="Client's email" hint={EMAIL_CORRECTION_HINT} error={correctionError}>
				{#snippet children(a)}<input class="input" type="email" bind:value={correction} autocomplete="off" placeholder="name@company.com" {...a.input} data-testid="meeting-client-email" />{/snippet}
			</Field>
			<button type="button" class="btn text" onclick={keepOnFile} data-testid="meeting-client-keep">Keep the email on file</button>
		</div>
	{/if}
	{#if editable}
		<div class="add">
			<Field label="Add a guest" optional error={addError}>
				{#snippet children(a)}<input class="input" type="email" bind:value={draft} oninput={() => (addError = null)} onkeydown={onkey} autocomplete="off" placeholder="name@company.com" {...a.input} data-testid="meeting-guest-input" />{/snippet}
			</Field>
			<button type="button" class="btn quiet" onclick={add} data-testid="meeting-guest-add">Add guest</button>
		</div>
	{/if}
</div>

<style>
	.guests {
		display: grid;
		gap: var(--space-2);
	}
	.copy-label {
		font: var(--t-label);
		color: var(--text-2);
	}
	ul {
		margin: 0;
		padding: 0;
		list-style: none;
		display: grid;
		gap: 2px;
	}
	li {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		overflow-wrap: anywhere;
	}
	.who {
		min-width: 0;
		flex: 1 1 12rem;
	}
	li.missing {
		color: var(--text-2);
	}
	.mail {
		display: block;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.change,
	.add {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-end;
		gap: var(--space-2);
	}
</style>
