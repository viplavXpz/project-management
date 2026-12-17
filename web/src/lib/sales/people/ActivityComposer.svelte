<script lang="ts">
	/**
	 * The one box at the top of Activity (16 Dec 2026, design D): Note, WhatsApp or Email, chosen
	 * with the switch at its right. Note adds to the history; WhatsApp keeps the 24-hour window and
	 * the templates; Email keeps the templates, the reply in a thread and Connect Google. A way the
	 * lead cannot be reached is greyed and says why when chosen.
	 */
	import { page } from '$app/state';
	import ConnectGoogle from '../google/ConnectGoogle.svelte';
	import EmailComposer from '../google/EmailComposer.svelte';
	import { WHY_NOT } from '../google/composer';
	import type { EmailView } from '../google/types';
	import Composer from '../whatsapp/Composer.svelte';
	import type { WaThread } from '../whatsapp/types';
	import type { ComposeMode, WaPhase } from './activity';
	import NoteBox from './NoteBox.svelte';

	let {
		personId,
		mode = $bindable('note'),
		wa,
		waPhase,
		waSending = false,
		waSendingTemplate = null,
		waProblem = '',
		waOff = '',
		onwasend,
		onwatemplate,
		onwaretry,
		email,
		emailFailed = '',
		emailOff = '',
		threadId = $bindable(null),
		followUp = false,
		onemailsent,
		autofocus = false
	}: {
		personId: string;
		mode?: ComposeMode;
		wa: WaThread | null;
		waPhase: WaPhase;
		waSending?: boolean;
		/** The WhatsApp template on its way now, by name. */
		waSendingTemplate?: string | null;
		waProblem?: string;
		/** Why WhatsApp is not possible for this lead (greyed); empty when it is. */
		waOff?: string;
		onwasend: (text: string) => Promise<boolean>;
		onwatemplate: (name: string) => void;
		onwaretry: () => void;
		email: EmailView | null;
		emailFailed?: string;
		/** Why email is not possible for this lead (greyed); empty when it is. */
		emailOff?: string;
		threadId?: string | null;
		/** Opened for a due Email next action: the follow-up template first. */
		followUp?: boolean;
		onemailsent: (actionDone?: boolean) => void;
		/** Put the focus in the box when the mode opens (the WhatsApp menu item, "WhatsApp instead"). */
		autofocus?: boolean;
	} = $props();

	const MODES: { value: ComposeMode; label: string }[] = [
		{ value: 'note', label: 'Note' },
		{ value: 'whatsapp', label: 'WhatsApp' },
		{ value: 'email', label: 'Email' }
	];
	const off = (m: ComposeMode) => (m === 'whatsapp' ? waOff : m === 'email' ? emailOff : '');
	const emailBlock = $derived(
		email && !email.can_send && ['no_email', 'opted_out', 'bounced'].includes(email.why_not ?? '') ? WHY_NOT[email.why_not ?? ''] : null
	);
</script>

<div class="box" data-testid="activity-composer" data-mode={mode}>
	<div class="seg" role="group" aria-label="Write">
		{#each MODES as m (m.value)}
			<button
				type="button"
				class="opt"
				class:off={off(m.value) !== ''}
				aria-pressed={mode === m.value}
				onclick={() => (mode = m.value)}
				data-testid="compose-{m.value}">{m.label}</button
			>
		{/each}
	</div>
	<div class="body">
		{#if mode === 'note'}
			<NoteBox {personId} bare />
		{:else if mode === 'whatsapp'}
			<section class="mode" aria-label="WhatsApp" data-testid="wa-tab">
				{#if waOff}
					<p class="why" data-testid="wa-off">No WhatsApp: {waOff}.</p>
				{:else if waPhase === 'loading'}
					<p class="why" role="status">Loading…</p>
				{:else if waPhase === 'claim'}
					<p class="why">No rep has this lead yet. Claim them in the Inbox to write.</p>
				{:else if waPhase === 'gone'}
					<p class="why">We could not find this lead.</p>
				{:else if waPhase === 'failed' || !wa}
					<p class="why" role="alert">We could not load the messages. <button type="button" class="btn text small" onclick={onwaretry}>Try again</button></p>
				{:else}
					{#if waProblem}<p class="problem" role="alert">{waProblem}</p>{/if}
					<Composer thread={wa} sending={waSending} sendingTemplate={waSendingTemplate} {autofocus} onsend={onwasend} ontemplate={onwatemplate} />
				{/if}
			</section>
		{:else}
			<section class="mode" aria-label="Email" data-testid="email-tab">
				{#if emailOff && !email}
					<p class="why" data-testid="email-off">No email: {emailOff}.</p>
				{:else if emailFailed}
					<p class="why" role="alert">{emailFailed}</p>
				{:else if !email}
					<p class="why" role="status">Loading…</p>
				{:else}
					{#if email.google.state !== 'connected'}
						<!-- Back from Google with the Email box open. -->
						<ConnectGoogle status={email.google} returnTo="{page.url.pathname}?tab=email" compact />
					{/if}
					{#if emailBlock}
						<p class="why" data-testid="email-person-block">{emailBlock}</p>
					{:else if email.google.state === 'connected'}
						<EmailComposer {personId} view={email} {followUp} bind:threadId onsent={onemailsent} />
					{/if}
				{/if}
			</section>
		{/if}
	</div>
</div>

<style>
	.box {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		align-items: start;
		gap: var(--space-2);
		padding: var(--space-2);
		border: 1px solid var(--control-line);
		border-radius: var(--radius-card);
		background: var(--surface-1);
	}
	.body {
		grid-column: 1;
		grid-row: 1;
		min-width: 0;
	}
	.seg {
		grid-column: 2;
		grid-row: 1;
		display: flex;
		gap: 2px;
		padding: 2px;
		border-radius: var(--radius-input);
		background: var(--surface-2);
	}
	/* WhatsApp and Email need the box's width: the switch stands on its own row above them. */
	.box:not([data-mode='note']) {
		grid-template-columns: minmax(0, 1fr);
	}
	.box:not([data-mode='note']) .seg {
		grid-column: 1;
		justify-self: end;
	}
	.box:not([data-mode='note']) .body {
		grid-row: 2;
	}
	.opt {
		min-height: var(--hit-s);
		padding: 0 var(--space-2);
		border: 0;
		border-radius: 6px;
		background: transparent;
		color: var(--text-2);
		font: var(--t-tiny);
		font-weight: 600;
		cursor: pointer;
	}
	.opt:hover {
		color: var(--text-strong);
	}
	.opt[aria-pressed='true'] {
		background: var(--surface-3);
		color: var(--text-strong);
	}
	.opt.off {
		text-decoration: line-through;
		text-decoration-color: var(--text-2);
	}
	/* The note box sits flat in the frame: the frame is its border. */
	.body :global(.note.bare textarea) {
		border: 0;
		background: transparent;
		padding: var(--space-1) var(--space-2);
	}
	.body :global(.note.bare textarea:focus-visible) {
		outline: none;
	}
	.box:focus-within {
		border-color: var(--text-2);
	}
	.mode {
		display: grid;
		gap: var(--space-2);
	}
	/* The WhatsApp box and the email form inside the frame: no second frame. */
	.mode :global(.composer) {
		padding: 0;
		border-top: 0;
		margin-top: 0;
	}
	.why {
		margin: 0;
		padding: var(--space-1) var(--space-2);
		color: var(--text-2);
		font: var(--t-label);
		font-weight: 400;
	}
	.problem {
		margin: 0;
		color: var(--danger);
	}
	@media (max-width: 767px) {
		.box {
			grid-template-columns: minmax(0, 1fr);
		}
		.seg {
			grid-column: 1;
			grid-row: 1;
			justify-self: end;
		}
		.body {
			grid-row: 2;
		}
		.opt {
			min-height: 36px;
			font: var(--t-label);
		}
	}
</style>
