<script lang="ts">
	/**
	 * Settings > You > Email and calendar: the signed-in person's own Google connection (UI
	 * redesign, call 4: it moved here from the Sales settings' Email section; the templates stay
	 * there). Google brings the person back to `/settings/email?google=<outcome>`, said here.
	 */
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import { api, sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import ConnectGoogle from './ConnectGoogle.svelte';
	import { OUTCOME, mailCheckLine, type GoogleStatus } from './types';

	/** Where Google brings the person back. */
	const RETURN_TO = '/settings/email';

	let status = $state<GoogleStatus | null>(null);
	let message = $state('');
	const mutator = createMutator();

	// A code this page has no words for is still a failure to say (never a silent return from Google).
	const asked = $derived(page.url.searchParams.get('google') ?? '');
	const outcome = $derived(OUTCOME[asked] ?? (asked ? OUTCOME.failed : undefined));
	const checked = $derived(status ? mailCheckLine(status) : null);

	async function load() {
		try {
			const res = await api(fetch, '/api/sales/google');
			if (res.ok) status = (await res.json()) as GoogleStatus;
		} catch {
			message = 'Your Google connection could not be loaded. Check your connection and try again.';
		}
	}

	onMount(load);

	async function disconnect() {
		const r = await mutator.run(() => sendJson(fetch, 'DELETE', '/api/sales/google'), {
			done: 'Google is disconnected',
			invalidate: false,
			onOk: load
		});
		message = messageOf(r);
	}
</script>

<section class="connection" aria-label="Your Google connection" data-testid="google-connection">
	{#if outcome}
		<p class="outcome" class:bad={!outcome.ok} role="status" data-testid="google-outcome">{outcome.text}</p>
	{/if}
	{#if status}
		<ConnectGoogle {status} returnTo={RETURN_TO} ondisconnect={disconnect} />
	{/if}
	{#if checked}
		<p class="checked" class:bad={checked.late} data-testid="google-checked">{checked.text}</p>
	{/if}
	<FormMessage {message} />
</section>

<style>
	.connection {
		display: grid;
		gap: var(--space-4);
	}
	.outcome {
		margin: 0;
	}
	.outcome.bad,
	.checked.bad {
		color: var(--danger);
	}
	.checked {
		margin: 0;
		color: var(--text-2);
	}
</style>
