<script lang="ts">
	/**
	 * Sales settings, the day (lane B, design §9.1–9.3): the retry rule and working hours, the
	 * same for every rep. Each rep's own day (target, days, time zone, countries, away) is set in
	 * Settings > Team (UX review 7.7), so this page is one form under one Save (ruling 1.2).
	 */
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import { api, sendJson } from '$lib/api/client';
	import SettingRow from '../settings/SettingRow.svelte';
	import UnitBox from '../settings/UnitBox.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { timeOptions } from '$lib/admin/hours';
	import { isDirty, snapshot } from '../settings/dirty';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { rangeProblem, retryConsequence } from '../settings/words';
	import type { DaySettings } from './types';
	import { daySettingsBody, retriesHint } from './day-settings';

	const me = $derived(page.data.me);
	const canSettings = $derived(!!me?.sales_caps?.includes('sales.settings'));

	let loaded = $state(false);
	let retries = $state(true);
	let maxTries = $state(5);
	let gap = $state(2);
	let alternate = $state(true);
	let start = $state('09:00');
	let end = $state('18:00');
	let baseline = $state<string | null>(null);
	/** The last saved retry numbers: sent when Retries is off and the folded fields are not valid. */
	let saved = { maxTries: 5, gap: 2 };
	let message = $state('');
	let attempt = $state(0);
	const mutator = createMutator();

	async function getJson<T>(path: string): Promise<T | null> {
		const res = await api(fetch, path);
		return res.ok ? ((await res.json()) as T) : null;
	}

	async function load() {
		const s = await getJson<DaySettings>('/api/sales/settings/day');
		if (s) {
			retries = s.retry.enabled ?? true;
			maxTries = s.retry.max_tries;
			gap = s.retry.gap_working_days;
			alternate = s.retry.alternate_half_day;
			start = s.hours.start.slice(0, 5);
			end = s.hours.end.slice(0, 5);
			saved = { maxTries, gap };
			baseline = snapshot(values());
		}
		loaded = true;
	}

	$effect(() => {
		if (browser && canSettings) void load();
	});

	const triesProblem = $derived(rangeProblem(maxTries, 1, 10));
	const gapProblem = $derived(rangeProblem(gap, 1, 10));
	const consequence = $derived(triesProblem || gapProblem ? '' : retryConsequence(Number(maxTries), Number(gap)));

	const values = () => [retries, Number(maxTries), Number(gap), alternate, start, end];
	/** Whether the day form differs from what is saved (the page's one Save asks). */
	export const changed = () => isDirty(values(), baseline);

	/** Saves the day form; true when saved. The page's one Save calls it. */
	export async function save(): Promise<boolean> {
		message = '';
		// Folded away, so they cannot be mended: keep what was saved.
		if (!retries) {
			if (triesProblem) maxTries = saved.maxTries;
			if (gapProblem) gap = saved.gap;
		}
		if (triesProblem || gapProblem) {
			message = 'Check the numbers: tries and days each use 1 to 10.';
			attempt++;
			return false;
		}
		const body = daySettingsBody({ retries, maxTries, gap, alternate, start, end });
		const result = await mutator.run(() => sendJson(fetch, 'PUT', '/api/sales/settings/day', body), {
			done: 'Day settings saved',
			invalidate: false,
			messages: {
				max_tries_out_of_range: 'Tries must be between 1 and 10.',
				gap_out_of_range: 'The gap must be between 1 and 10 working days.',
				hours_invalid: 'The day must end after it starts.'
			}
		});
		message = messageOf(result);
		if (result.status === 'error') attempt++;
		else {
			saved = { maxTries: Number(maxTries), gap: Number(gap) };
			baseline = snapshot(values());
		}
		return result.status !== 'error';
	}
</script>

{#if canSettings}
	<section class="day" aria-label="The day" data-testid="day-settings">
		<FormMessage {message} {attempt} />

		<form class="rule" onsubmit={(e) => { e.preventDefault(); void save(); }} novalidate aria-label="Retry rule and working hours">
			<h2 class="h">Tries and retries</h2>
			<SettingRow label="Retries (Try again)" hint={retriesHint(retries)}>
				{#snippet children(a)}<input type="checkbox" class="switch" role="switch" bind:checked={retries} {...a.input} data-testid="day-retries" />{/snippet}
			</SettingRow>
			{#if retries}
				<SettingRow label="Tries per rep before the lead moves on" hint="1 to 10. A try is a call that was not answered. When a rep's tries run out, the lead goes to another rep once, then waits in Parked." error={triesProblem || null}>
					{#snippet children(a)}<UnitBox unit={Number(maxTries) === 1 ? 'try' : 'tries'} min={1} max={10} bind:value={maxTries} {...a.input} data-testid="day-max-tries" />{/snippet}
				</SettingRow>
				<SettingRow label="Working days between tries" hint="1 to 10." error={gapProblem || null}>
					{#snippet children(a)}<UnitBox unit={Number(gap) === 1 ? 'day' : 'days'} min={1} max={10} bind:value={gap} {...a.input} data-testid="day-gap" />{/snippet}
				</SettingRow>
				{#if consequence}<p class="sum" data-testid="day-consequence">{consequence}</p>{/if}
				<SettingRow label="Alternate morning and afternoon" hint={alternate ? 'A retry is at the other half of the day from the call before it: a morning call is followed by an afternoon one.' : 'A retry is at the same half of the day as the call before it.'}>
					{#snippet children(a)}<input type="checkbox" class="switch" role="switch" bind:checked={alternate} {...a.input} />{/snippet}
				</SettingRow>
			{/if}
			<h2 class="h">Working hours</h2>
			<SettingRow label="Working hours start">
				{#snippet children(a)}<Select bind:value={start} options={timeOptions([start])} {...a.kit} testid="day-start" />{/snippet}
			</SettingRow>
			<SettingRow label="Working hours end" hint="The hours are each person's own time, in the time zone set for them in Settings › Sales team.">
				{#snippet children(a)}<Select bind:value={end} options={timeOptions([end])} {...a.kit} testid="day-end" />{/snippet}
			</SettingRow>
		</form>
	</section>
{/if}

<style>
	.rule {
		display: grid;
		margin-bottom: var(--space-6);
	}
	/* A section's heading, not another field label (round 4, ui no. 8: on a phone "Tries and
	   retries" read like "Tries per rep…" under it): the kit's section size, with the room between
	   sections above it (docs/ui-components.md, "Space"). */
	.h {
		margin: var(--space-7) 0 0;
		font: var(--t-head);
		color: var(--text-strong);
	}
	.rule .h:first-child {
		margin-top: 0;
	}
	.sum {
		margin: var(--space-3) 0 0;
		color: var(--text-2);
		max-width: 36rem;
	}
</style>
