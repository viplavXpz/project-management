<script lang="ts">
	/**
	 * Admin > System > AI helper: the studio's on/off switch, how many messages one person may
	 * send a day, and the monthly allowance, shown as approximate money with this month's use.
	 */
	import { untrack } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import { assistant } from '$lib/assistant/instance';
	import { aboutUsd, tokensToUsd, usdToTokens } from '$lib/assistant/price';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';

	interface Settings {
		enabled: boolean;
		daily_messages: number;
		monthly_tokens: number;
		month_tokens_used: number;
	}
	let { settings, readOnly = false }: { settings: Settings; readOnly?: boolean } = $props();

	const mutator = useMutator();
	// Dollars are what the admin edits; the tokens sent stay exact until the figure is changed.
	let startUsd = $state(untrack(() => Math.round(tokensToUsd(settings.monthly_tokens) * 100) / 100));
	let startTokens = $state(untrack(() => settings.monthly_tokens));
	let enabled = $state(untrack(() => settings.enabled));
	// A number input binds a number, or null while it is empty.
	let daily = $state<number | null>(untrack(() => settings.daily_messages));
	let usd = $state<number | null>(startUsd);
	let message = $state('');
	let attempt = $state(0);
	let touched = $state(false);

	const dailyOk = $derived(typeof daily === 'number' && Number.isInteger(daily) && daily >= 1 && daily <= 1000);
	const usdOk = $derived(typeof usd === 'number' && Number.isFinite(usd) && usd >= 0 && usd <= 600);
	const used = $derived(aboutUsd(tokensToUsd(settings.month_tokens_used)));
	const cap = $derived(aboutUsd(tokensToUsd(settings.monthly_tokens)));

	async function save(e: SubmitEvent) {
		e.preventDefault();
		touched = true;
		message = '';
		if (!dailyOk || !usdOk || daily === null || usd === null) return;
		const dailyN = daily;
		const usdN = usd;
		const tokens = usdN === startUsd ? startTokens : usdToTokens(usdN);
		const result = await mutator.run(
			() => sendJson(fetch, 'PUT', '/api/assistant/settings', { enabled, daily_messages: dailyN, monthly_tokens: tokens }),
			{
				done: 'Saved',
				trigger: e.submitter as HTMLElement | null,
				onOk: async () => {
					startUsd = usdN;
					startTokens = tokens;
					// The Ask button shows or hides at once for this admin too.
					await assistant.refreshStatus();
				}
			}
		);
		message = messageOf(result);
		if (result.status === 'error') attempt++;
	}
</script>

<section aria-labelledby="h-ai" class="ai" data-testid="ai-helper">
	<h2 id="h-ai">AI helper</h2>
	<p class="what">
		When it is on, the studio's people get an <strong>Ask</strong> button at the top of every page (or press <kbd>/</kbd>). It answers questions about the portal,
		shows where things are with steps drawn on the screen, and prepares changes such as a new project for the person to confirm. Clients never see it. More under
		<a href="/help">Help</a>.
	</p>
	{#if settings.enabled && assistant.reason === 'not_configured'}
		<p class="warn" role="status" data-testid="ai-no-key">
			It is switched on, but the server has no Gemini key yet, so the Ask button stays hidden. Whoever runs the server adds <code>GEMINI_API_KEY</code> to its settings file
			and restarts it.
		</p>
	{:else if settings.enabled && assistant.available}
		<p class="use" role="status">It is on: the Ask button is at the top right, beside the bell.</p>
	{/if}
	<form onsubmit={save} novalidate>
		<p class="toggle">
			<input id="ai-on" type="checkbox" role="switch" class="switch" bind:checked={enabled} disabled={readOnly} />
			<label for="ai-on">The AI helper is {enabled ? 'on' : 'off'}</label>
		</p>
		<Field label="Messages per person per day" error={touched && !dailyOk ? 'Enter a whole number from 1 to 1,000.' : null}>
			{#snippet children(a)}
				<input class="input" type="number" inputmode="numeric" min="1" max="1000" step="1" bind:value={daily} disabled={readOnly} {...a.input} />
			{/snippet}
		</Field>
		<Field
			label="Monthly allowance, in US dollars"
			error={touched && !usdOk ? 'Enter an amount from 0 to 600.' : null}
			hint="An estimate from the model's price, not an invoice. The helper stops answering for the month when it is used up."
		>
			{#snippet children(a)}
				<input class="input" type="number" inputmode="decimal" min="0" max="600" step="0.5" bind:value={usd} disabled={readOnly} {...a.input} />
			{/snippet}
		</Field>
		<p class="use" data-testid="ai-use">This month the studio has used {used} of {cap}.</p>
		<FormMessage {message} {attempt} />
		{#if !readOnly}
			<p><button type="submit" class="btn" aria-disabled={mutator.busy ? 'true' : undefined}>Save</button></p>
		{:else}
			<p class="use">Not available while you are viewing the portal as someone else.</p>
		{/if}
	</form>
</section>

<style>
	.ai {
		display: grid;
		gap: var(--space-3);
		max-width: var(--read);
		margin-top: var(--space-7);
	}
	h2 {
		margin: 0;
	}
	.what {
		margin: 0;
		color: var(--text-2);
	}
	.warn {
		margin: 0;
		padding: var(--space-3) var(--space-4);
		border: 1px solid var(--warning);
		border-radius: var(--radius-input);
	}
	kbd,
	code {
		padding: 0 var(--space-1);
		border-radius: var(--radius-s);
		background: var(--surface-2);
		font: var(--t-label);
	}
	form {
		display: grid;
		gap: var(--space-4);
	}
	form p {
		margin: 0;
	}
	.toggle {
		display: flex;
		align-items: center;
		gap: var(--space-3);
	}
	.use {
		color: var(--text-2);
	}
</style>
