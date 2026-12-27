<script lang="ts">
	/**
	 * The one box at the top of Activity (16 Dec 2026, design D): Note, WhatsApp or Email. Note adds
	 * to the history; WhatsApp keeps the 24-hour window and the templates; Email keeps the
	 * templates, the reply in a thread and Connect Google. A way the lead cannot be reached is
	 * greyed and says why when chosen.
	 *
	 * One design for the three (owner, 17 Dec): one frame; on top the Note · WhatsApp · Email row
	 * (the list's own icons) and, at its right, one short line saying where the words go; then the
	 * fields; then the same foot, help on the left and the one main button on the right. Only the
	 * middle differs. Choosing what to write lives only here: the list's filter is a "Show" list.
	 */
	import { page } from '$app/state';
	import ConnectGoogle from '../google/ConnectGoogle.svelte';
	import EmailComposer from '../google/EmailComposer.svelte';
	import { WHY_NOT } from '../google/composer';
	import type { EmailView } from '../google/types';
	import Composer from '../whatsapp/Composer.svelte';
	import type { WaThread } from '../whatsapp/types';
	import Icon from '$lib/ui/Icon.svelte';
	import { composerMode } from '../whatsapp/composer';
	import { windowLine } from '../whatsapp/window';
	import { ACTIVITY_ICON, type ComposeMode, type WaPhase } from './activity';
	import NoteBox from './NoteBox.svelte';

	let {
		personId,
		leadName = '',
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
		/** The lead's name, for "Not sent to Ankit" over a note. */
		leadName?: string;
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

	const MODES: { value: ComposeMode; label: string; icon: string }[] = [
		{ value: 'note', label: 'Note', icon: ACTIVITY_ICON.note },
		{ value: 'whatsapp', label: 'WhatsApp', icon: ACTIVITY_ICON.whatsapp },
		{ value: 'email', label: 'Email', icon: ACTIVITY_ICON.email }
	];
	const off = (m: ComposeMode) => (m === 'whatsapp' ? waOff : m === 'email' ? emailOff : '');
	const emailBlock = $derived(
		email && !email.can_send && ['no_email', 'opted_out', 'bounced'].includes(email.why_not ?? '') ? WHY_NOT[email.why_not ?? ''] : null
	);
	const first = $derived(leadName.trim().split(/\s+/)[0] ?? '');
	/** The WhatsApp box is ready to write (text or templates): its 24-hour line goes on top. */
	const waReady = $derived(!waOff && waPhase === 'ready' && wa !== null && composerMode(wa) !== 'blocked');
	const emailReady = $derived(!!email && email.google.state === 'connected' && !emailBlock);
</script>

<div class="box" data-testid="activity-composer" data-mode={mode}>
	<div class="top">
		<div class="seg" role="group" aria-label="Write">
			{#each MODES as m (m.value)}
				<button
					type="button"
					class="opt"
					class:off={off(m.value) !== ''}
					aria-pressed={mode === m.value}
					onclick={() => (mode = m.value)}
					data-testid="compose-{m.value}"><span class="oi" aria-hidden="true"><Icon path={m.icon} size={14} /></span>{m.label}{#if off(m.value)}<span class="sr-only">, not available</span>{/if}</button
				>
			{/each}
		</div>
		<!-- Where the words go, in one short line: the same place in all three. -->
		{#if mode === 'note'}
			<p class="where" data-testid="compose-where">{first ? `Not sent to ${first}` : 'Not sent to the lead'}</p>
		{:else if mode === 'whatsapp' && waReady && wa}
			<p class="where" class:closed={wa.window.state !== 'open'} data-testid="wa-window">{windowLine(wa.window, wa.messages.length > 0)}</p>
		{:else if mode === 'email' && emailReady && email?.google.email}
			<p class="where" data-testid="compose-where">From {email.google.email}</p>
		{/if}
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
					<Composer thread={wa} sending={waSending} sendingTemplate={waSendingTemplate} {autofocus} bare onsend={onwasend} ontemplate={onwatemplate} />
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
						{#if email.address}
							<p class="to" data-testid="email-to"><span class="to-l">To</span><span class="to-v">{email.address}</span></p>
						{/if}
						<EmailComposer {personId} view={email} {followUp} bind:threadId onsent={onemailsent} />
					{/if}
				{/if}
			</section>
		{/if}
	</div>
</div>

<style>
	/* One frame for the three. The fields inside keep their own edge (the kit's .input). */
	.box {
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
	}
	.box:focus-within {
		border-color: var(--control-line);
	}
	.top {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
		padding: var(--space-2);
		border-bottom: 1px solid var(--border);
	}
	.seg {
		display: inline-flex;
		gap: 2px;
		padding: 2px;
		border-radius: var(--radius-input);
		background: var(--surface-2);
	}
	.opt {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		min-height: var(--hit-s);
		padding: 0 10px;
		border: 0;
		border-radius: 6px;
		background: transparent;
		color: var(--text-2);
		font: var(--t-label);
		font-weight: 600;
		cursor: pointer;
	}
	.oi {
		display: inline-flex;
	}
	.opt:hover {
		color: var(--text-strong);
	}
	.opt[aria-pressed='true'] {
		background: var(--surface-3);
		color: var(--text-strong);
	}
	/* A way the lead cannot be reached: its icon faded with a slash through it, the word never
	   struck (UI round 2, no. 8: a struck "Email" read as deleted), and ", not available" for a
	   screen reader (round 3, ux no. 9: the fade alone told nobody); choosing it says why. */
	.opt.off .oi {
		position: relative;
	}
	.opt.off .oi :global(svg) {
		opacity: 0.45;
	}
	.opt.off .oi::after {
		content: '';
		position: absolute;
		left: 50%;
		top: 50%;
		width: 18px;
		border-top: 1.5px solid currentColor;
		transform: translate(-50%, -50%) rotate(-45deg);
	}
	.where {
		margin: 0 0 0 auto;
		min-width: 0;
		font: var(--t-tiny);
		color: var(--text-2);
		text-align: end;
	}
	.where.closed {
		color: var(--text);
	}
	.body {
		display: grid;
		gap: var(--space-2);
		padding: var(--space-3);
		min-width: 0;
	}
	.mode {
		display: grid;
		gap: var(--space-2);
		min-width: 0;
	}
	/* "To" reads like a field's label and its value, above the email's own fields. */
	.to {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text);
		overflow-wrap: anywhere;
	}
	.to-l {
		color: var(--text-strong);
		font-weight: 600;
	}
	/* The email form keeps its fields; inside the frame it takes the frame's spacing and the same
	   foot as Note and WhatsApp: the reason or help on the left, Send on the right. */
	.mode :global(.composer.ui-form) {
		margin-top: 0;
	}
	.mode :global(.composer .actions) {
		justify-content: flex-end;
	}
	.mode :global(.composer .actions .why) {
		margin-right: auto;
		font: var(--t-tiny);
	}
	.why {
		margin: 0;
		color: var(--text-2);
		font: var(--t-label);
		font-weight: 400;
	}
	.problem {
		margin: 0;
		color: var(--danger);
	}
	@media (max-width: 767px) {
		/* The line under the row, not squeezed beside it. */
		.where {
			flex-basis: 100%;
			margin-left: 0;
			padding: 0 var(--space-1);
			text-align: start;
		}
		.opt {
			font: var(--t-label);
			font-weight: 600;
		}
	}
</style>
