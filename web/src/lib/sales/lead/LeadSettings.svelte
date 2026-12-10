<script lang="ts">
	/** Sales settings section: when the team board raises a flag, and the reasons for "not going ahead". */
	import { api, sendJson } from '$lib/api/client';
	import type { components } from '$lib/api/schema';
	import Field from '$lib/ui/Field.svelte';
	import SettingsFoot from '../settings/SettingsFoot.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { fromForm, toForm, SETTINGS_MESSAGES, type SettingsForm } from './settings';

	type Settings = components['schemas']['LeadSettings'];

	/** The two pages that share this form: when the board raises a flag, and the reasons list. */
	let { part }: { part: 'board' | 'reasons' } = $props();

	let form = $state<SettingsForm | null>(null);
	let message = $state('');
	let failed = $state(false);
	const mutator = createMutator();

	$effect(() => {
		void (async () => {
			try {
				const res = await api(fetch, '/api/sales/settings/lead');
				if (res.ok) form = toForm((await res.json()) as Settings);
				else failed = true;
			} catch {
				failed = true;
			}
		})();
	});

	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (!form) return;
		message = '';
		const result = await mutator.run<Settings>(() => sendJson(fetch, 'PUT', '/api/sales/settings/lead', fromForm(form!)), {
			messages: SETTINGS_MESSAGES,
			done: part === 'board' ? 'Team board settings saved' : 'Reasons saved',
			invalidate: false,
			onOk: (data) => {
				if (data) form = toForm(data);
			}
		});
		message = messageOf(result);
	}
</script>

<section aria-labelledby="lead-settings-h" class="lead-settings" data-testid="lead-settings">
	<h2 id="lead-settings-h" class="label">{part === 'board' ? 'Team board' : 'Reasons'}</h2>
	{#if failed}
		<p class="muted">The team board settings could not be loaded.</p>
	{:else if form}
		<form onsubmit={save} novalidate>
			{#if part === 'board'}
			<Field label="Pick-up flag: under this share of the team's, in percent" hint="A rep whose pick-up rate is under this is flagged." width="date">
				{#snippet children(a)}<input class="input" type="number" min="1" max="100" bind:value={form!.pickupPercent} {...a.input} />{/snippet}
			</Field>
			<Field label="Pick-up flag: working days to look at" width="date">
				{#snippet children(a)}<input class="input" type="number" min="1" max="14" bind:value={form!.pickupDays} {...a.input} />{/snippet}
			</Field>
			<Field label="Pick-up flag: fewest dials" hint="Fewer dials than this are never flagged." width="date">
				{#snippet children(a)}<input class="input" type="number" min="0" bind:value={form!.pickupMinDials} {...a.input} />{/snippet}
			</Field>
			<Field label="Late follow-ups before a rep is flagged" hint="More than this number is flagged." width="date">
				{#snippet children(a)}<input class="input" type="number" min="0" bind:value={form!.lateFollowUps} {...a.input} />{/snippet}
			</Field>
			<Field label="Fresh leads: warn when they cover fewer working days than this" width="date">
				{#snippet children(a)}<input class="input" type="number" min="1" max="60" bind:value={form!.freshDays} {...a.input} />{/snippet}
			</Field>
			{:else}
			<Field label="Reasons for not going ahead" hint="One per line." width="full">
				{#snippet children(a)}<textarea class="input" rows="7" bind:value={form!.reasons} {...a.input}></textarea>{/snippet}
			</Field>
			{/if}
			<FormMessage {message} />
			<SettingsFoot><button type="submit" class="btn" aria-disabled={mutator.busy ? 'true' : undefined}>{mutator.busy ? 'Saving' : 'Save'}</button></SettingsFoot>
		</form>
	{/if}
</section>

<style>
	.lead-settings form {
		display: grid;
		gap: var(--space-4);
		justify-items: start;
	}
	.lead-settings form :global(.foot) {
		justify-self: stretch;
	}
	.muted {
		color: var(--text-2);
	}
</style>
