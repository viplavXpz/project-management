<script lang="ts">
	/** Sales settings section: when the team board raises a flag, and the reasons for "not going ahead". */
	import { api, sendJson } from '$lib/api/client';
	import type { components } from '$lib/api/schema';
	import Field from '$lib/ui/Field.svelte';
	import SettingsFoot from '../settings/SettingsFoot.svelte';
	import UnitBox from '../settings/UnitBox.svelte';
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

<section aria-label={part === 'board' ? 'Team board' : 'Reasons'} class="lead-settings" data-testid="lead-settings">
	{#if failed}
		<p class="muted">The team board settings could not be loaded.</p>
	{:else if form}
		<form onsubmit={save} novalidate class:wide={part === 'reasons'}>
			{#if part === 'board'}
			<p class="intro">The team board flags a rep when one of these is true.</p>
			<div class="rules">
				<p class="rule" data-testid="rule-pickup">
					Flag a rep whose pick-up rate is under
					<UnitBox bind:value={form!.pickupPercent} min={1} max={100} aria-label="Pick-up rate, percent of the team's" data-testid="board-pickup-percent" />
					<span class="nw">% of the team's</span> over the last
					<UnitBox bind:value={form!.pickupDays} min={1} max={14} aria-label="Working days to look at" data-testid="board-pickup-days" />
					<span class="nw">working days,</span> once they have made
					<UnitBox bind:value={form!.pickupMinDials} min={0} aria-label="Fewest dials before a rep is flagged" data-testid="board-pickup-dials" />
					<span class="nw">dials.</span>
				</p>
				<p class="rule" data-testid="rule-late">
					Flag a rep with more than
					<UnitBox bind:value={form!.lateFollowUps} min={0} aria-label="Late follow-ups before a rep is flagged" data-testid="board-late" />
					<span class="nw">late follow-ups.</span>
				</p>
				<p class="rule" data-testid="rule-fresh">
					Warn when fresh leads cover fewer than
					<UnitBox bind:value={form!.freshDays} min={1} max={60} aria-label="Working days fresh leads must cover" data-testid="board-fresh" />
					<span class="nw">working days.</span>
				</p>
			</div>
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
	/* The reasons box takes the whole width of the page's column. */
	.lead-settings form.wide {
		justify-items: stretch;
	}
	.nw {
		white-space: nowrap;
	}
	.intro {
		margin: 0;
		color: var(--text-2);
	}
	.rules {
		display: grid;
		gap: var(--space-4);
	}
	/* A rule is a sentence with its numbers inside it: the boxes sit in the line of words. */
	.rule {
		margin: 0;
		line-height: 2.5rem;
	}
	.rule :global(.box) {
		margin-inline: var(--space-1);
		vertical-align: middle;
	}
	.lead-settings form :global(.foot) {
		justify-self: stretch;
	}
	.muted {
		color: var(--text-2);
	}
</style>
