<script lang="ts">
	/**
	 * The "Connect Google" prompt: what the rep's Google connection is, and the one button that
	 * changes it. Used by the Email tab, Book meeting and the settings page's Email section.
	 * Connecting leaves the page for Google and comes back to `returnTo`.
	 */
	import { connectHref, type GoogleStatus } from './types';

	let {
		status,
		returnTo,
		compact = false,
		ondisconnect
	}: {
		status: GoogleStatus;
		/** The sales page to come back to after Google. */
		returnTo: string;
		/** One line, for a tab or a dialog. */
		compact?: boolean;
		/** Offered when connected (the settings page only). */
		ondisconnect?: () => void;
	} = $props();

	const href = $derived(connectHref(returnTo));
</script>

<div class="connect" class:compact data-testid="connect-google" data-state={status.state}>
	{#if status.state === 'not_set_up'}
		<p>Email is not set up yet.</p>
	{:else if status.state === 'connected'}
		<p>Connected to Google as <strong>{status.email}</strong>.</p>
		{#if ondisconnect}
			<button type="button" class="btn quiet" onclick={ondisconnect} data-testid="disconnect-google">Disconnect</button>
		{/if}
	{:else if status.state === 'needs_reconnect'}
		<p>Google stopped accepting the connection{status.email ? ` for ${status.email}` : ''}. Nothing was lost.</p>
		<a class="btn" {href} data-testid="reconnect-google">Reconnect Google</a>
	{:else}
		<p>
			{compact
				? 'Connect Google to send email and book meetings from your own account.'
				: 'Connect your Google account once. Email then goes from your own address, replies come back here, and meetings go on your own calendar.'}
		</p>
		<a class="btn" {href} data-testid="connect-google-button">Connect Google</a>
	{/if}
</div>

<style>
	.connect {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-4);
		padding: var(--space-3) var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
	}
	.connect p {
		margin: 0;
		color: var(--text-2);
		flex: 1 1 18rem;
	}
	.compact {
		padding: var(--space-2) var(--space-3);
	}
</style>
