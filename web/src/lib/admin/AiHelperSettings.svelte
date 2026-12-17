<script lang="ts">
	/**
	 * Settings > AI helper (its own page, under the page's heading): the studio's on/off switch, how many messages one person may
	 * send a day, and the monthly allowance, shown as approximate money with this month's use.
	 * A form page (ruling 1.2): the switch is part of the form and waits for the Save bar like the
	 * figures, so no line under it explains how the page saves.
	 */
	// Unsaved changes (1.1): lane E's SaveBar registers the shared guard, so this page has none of its own.
	import { untrack } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import { assistant } from '$lib/assistant/instance';
	import { moneyText, tokensToUsd, usdToTokens } from '$lib/assistant/price';
	import SaveBar from '$lib/ui/SaveBar.svelte';
	import Field from '$lib/ui/Field.svelte';
	import CopyMessage from './CopyMessage.svelte';
	import { messageFor } from './server-help';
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
	let usd = $state<number | null>(untrack(() => startUsd));
	let message = $state('');
	let attempt = $state(0);
	let touched = $state(false);
	/** What is saved, to tell what has changed (the switch, the day's limit, the allowance). */
	let savedOn = $state(untrack(() => settings.enabled));
	let savedDaily = $state<number | null>(untrack(() => settings.daily_messages));
	let justSaved = $state(false);
	const dirty = $derived(enabled !== savedOn || daily !== savedDaily || usd !== startUsd);
	$effect(() => {
		if (dirty) justSaved = false;
	});

	const dailyOk = $derived(typeof daily === 'number' && Number.isInteger(daily) && daily >= 1 && daily <= 1000);
	const usdOk = $derived(typeof usd === 'number' && Number.isFinite(usd) && usd >= 0 && usd <= 600);
	const used = $derived(moneyText(tokensToUsd(settings.month_tokens_used)));
	const cap = $derived(moneyText(tokensToUsd(settings.monthly_tokens)));
	/** How much of the allowance is used, 0 to 1 (a thin bar, so the owner can judge the figure). */
	const share = $derived(settings.monthly_tokens > 0 ? Math.min(1, settings.month_tokens_used / settings.monthly_tokens) : 0);
	const keyMessage = messageFor({
		what: 'The AI helper is switched on in the portal, but the server has no key for it, so nobody can use it.',
		ask: "Add the AI helper's key to the server's settings file and restart the server.",
		names: ['GEMINI_API_KEY']
	});

	async function save(e: SubmitEvent) {
		e.preventDefault();
		if (!dirty && !touched) return;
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
					savedOn = enabled;
					savedDaily = dailyN;
					justSaved = true;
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

<section aria-label="AI helper" class="ai" data-testid="ai-helper">
	{#if settings.enabled && assistant.reason === 'not_configured'}
		<div class="warn" role="status" data-testid="ai-no-key">
			<p>It is switched on, but the server has no key for it yet, so the Ask button stays hidden. Whoever runs your server can add it.</p>
			<CopyMessage text={keyMessage} />
		</div>
	{/if}
	<form onsubmit={save} novalidate>
		<div class="toggle">
			<input id="ai-on" type="checkbox" role="switch" class="switch" bind:checked={enabled} disabled={readOnly} />
			<label for="ai-on">The AI helper is {enabled ? 'on' : 'off'}</label>
		</div>
		<p class="what">
			Your team gets an <strong>Ask</strong> button (or the <kbd>/</kbd> key) to ask how things work and to prepare changes for them to confirm. Clients never see it.
			<a href="/help">More in Help</a>.
		</p>
		<Field label="Messages per person per day" error={touched && !dailyOk ? 'Enter a whole number from 1 to 1,000.' : null} hint="After this, that person must wait until tomorrow.">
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
		<div class="meter" data-testid="ai-use">
			<p>Used this month: {used} of {cap} limit (an estimate).</p>
			<div class="bar" role="meter" aria-label="Used this month" aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(share * 100)} aria-valuetext="{Math.round(share * 100)}% of the limit used">
				<span class="fill" class:full={share >= 1} style:width="{Math.round(share * 100)}%"></span>
			</div>
		</div>
		<FormMessage {message} {attempt} />
		{#if !readOnly}
			<SaveBar {dirty} busy={mutator.busy} saved={justSaved} />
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
	}
	.what {
		margin: 0;
		color: var(--text-2);
	}
	.warn {
		display: grid;
		gap: var(--space-2);
		padding: var(--space-3) var(--space-4);
		border: 1px solid var(--warning);
		border-radius: var(--radius-input);
	}
	.warn p {
		margin: 0;
	}
	.meter {
		display: grid;
		gap: var(--space-2);
	}
	.bar {
		height: 6px;
		border-radius: 3px;
		background: var(--surface-2);
		overflow: hidden;
	}
	.fill {
		display: block;
		height: 100%;
		background: var(--text-strong);
	}
	.fill.full {
		background: var(--danger);
	}
	kbd {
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
