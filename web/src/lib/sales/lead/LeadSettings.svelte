<script lang="ts">
	/** Sales settings section: when the team board raises a flag, and the reasons offered when a lead is closed. */
	import { api, sendJson } from '$lib/api/client';
	import type { components } from '$lib/api/schema';
	import Field from '$lib/ui/Field.svelte';
	import SaveBar from '$lib/ui/SaveBar.svelte';
	import UnitBox from '../settings/UnitBox.svelte';
	import SettingRow from '../settings/SettingRow.svelte';
	import { flagPreview, rangeProblem } from '../settings/words';
	import { isDirty, snapshot } from '../settings/dirty';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { fromForm, toForm, SETTINGS_MESSAGES, type SettingsForm } from './settings';

	type Settings = components['schemas']['LeadSettings'];

	/** The two pages that share this form: when the board raises a flag, and the reasons list. */
	let { part }: { part: 'board' | 'reasons' } = $props();

	let form = $state<SettingsForm | null>(null);
	let baseline = $state<string | null>(null);
	let saved = $state(false);
	let message = $state('');
	let failed = $state(false);
	let preview = $state('');
	const mutator = createMutator();

	const dirty = $derived(!!form && isDirty($state.snapshot(form), baseline));
	$effect(() => {
		if (dirty) saved = false;
	});

	// The numbers each take a range; a value outside it is said beside the box and not sent.
	const problems = $derived(
		form && part === 'board'
			? {
					pickupPercent: rangeProblem(form.pickupPercent, 1, 100),
					pickupDays: rangeProblem(form.pickupDays, 1, 14),
					pickupMinDials: rangeProblem(form.pickupMinDials, 0, 10000),
					lateFollowUps: rangeProblem(form.lateFollowUps, 0, 10000),
					freshDays: rangeProblem(form.freshDays, 1, 60)
				}
			: null
	);
	const anyProblem = $derived(problems ? Object.values(problems).find((p) => p) : '');

	$effect(() => {
		void (async () => {
			try {
				const res = await api(fetch, '/api/sales/settings/lead');
				if (res.ok) {
					form = toForm((await res.json()) as Settings);
					baseline = snapshot($state.snapshot(form));
				} else failed = true;
			} catch {
				failed = true;
			}
		})();
	});

	// How many reps the saved rules flag now (quiet when the board cannot be read).
	$effect(() => {
		if (part !== 'board') return;
		void (async () => {
			try {
				const res = await api(fetch, '/api/sales/board');
				if (!res.ok) return;
				const b = (await res.json()) as { reps: { flags: string[] }[] };
				preview = flagPreview(b.reps.filter((r) => r.flags.length > 0).length, b.reps.length);
			} catch {
				/* no preview */
			}
		})();
	});

	async function save(event?: SubmitEvent) {
		event?.preventDefault();
		if (!form || !dirty) return;
		message = '';
		if (anyProblem) {
			message = `Check the numbers. ${anyProblem}`;
			return;
		}
		saved = false;
		const result = await mutator.run<Settings>(() => sendJson(fetch, 'PUT', '/api/sales/settings/lead', fromForm(form!)), {
			messages: SETTINGS_MESSAGES,
			done: part === 'board' ? 'Team board settings saved' : 'Reasons saved',
			invalidate: false,
			onOk: (data) => {
				if (data) form = toForm(data);
				baseline = snapshot($state.snapshot(form));
				saved = true;
			}
		});
		message = messageOf(result);
	}
</script>

<section aria-label={part === 'board' ? 'Team board' : 'Reasons and waiting for'} class="lead-settings" data-testid="lead-settings">
	{#if failed}
		<p class="muted">The team board settings could not be loaded.</p>
	{:else if form}
		<form onsubmit={save} novalidate>
			{#if part === 'board'}
			<p class="intro">These rules decide when the Team page flags a rep who is behind, and warns about running out of leads. {preview}</p>
			<h2 class="h">Flag a rep</h2>
			<div class="rows" data-testid="rule-pickup">
				<SettingRow label="Answer rate below" hint="As a percent of the team average, 1 to 100. A rate of 100 % would flag nearly everyone." error={problems?.pickupPercent || null}>
					{#snippet children(a)}<UnitBox unit="%" bind:value={form!.pickupPercent} min={1} max={100} {...a.input} data-testid="board-pickup-percent" />{/snippet}
				</SettingRow>
				<SettingRow label="Measured over the last" hint="1 to 14 working days." error={problems?.pickupDays || null}>
					{#snippet children(a)}<UnitBox unit="working days" bind:value={form!.pickupDays} min={1} max={14} {...a.input} data-testid="board-pickup-days" />{/snippet}
				</SettingRow>
				<SettingRow label="Once they have made at least" hint="Fewest calls in that time before a rep can be flagged." error={problems?.pickupMinDials || null}>
					{#snippet children(a)}<UnitBox unit="calls" bind:value={form!.pickupMinDials} min={0} {...a.input} data-testid="board-pickup-dials" />{/snippet}
				</SettingRow>
			</div>
			<div class="rows" data-testid="rule-late">
				<SettingRow label="Flag a rep with more than" hint="Late follow-ups before a rep is flagged." error={problems?.lateFollowUps || null}>
					{#snippet children(a)}<UnitBox unit="late follow-ups" bind:value={form!.lateFollowUps} min={0} {...a.input} data-testid="board-late" />{/snippet}
				</SettingRow>
			</div>
			<h2 class="h">Warn the team</h2>
			<div class="rows" data-testid="rule-fresh">
				<SettingRow label="Warn when fresh leads cover fewer than" hint="1 to 60 working days." error={problems?.freshDays || null}>
					{#snippet children(a)}<UnitBox unit="working days" bind:value={form!.freshDays} min={1} max={60} {...a.input} data-testid="board-fresh" />{/snippet}
				</SettingRow>
			</div>
			{#if anyProblem}<p class="bad" role="alert">{anyProblem}</p>{/if}
			{:else}
			<h2 class="h">Why a lead is closed</h2>
			<Field label="Reasons offered when a lead is closed" hint="One per line, 1 to 20 reasons. The order here is the order in the list. Removing or renaming a reason does not change leads already closed with it." width="full">
				{#snippet children(a)}<textarea class="input" rows="7" bind:value={form!.reasons} {...a.input}></textarea>{/snippet}
			</Field>
			<h2 class="h">What a next action can wait for</h2>
			<Field label="What a next action can be waiting for" hint="One per line, 1 to 20. Reps pick one when they set a next action, or type their own words." width="full">
				{#snippet children(a)}<textarea class="input" rows="6" bind:value={form!.waiting} {...a.input} data-testid="waiting-for-list"></textarea>{/snippet}
			</Field>
			{/if}
			<FormMessage {message} />
			<SaveBar {dirty} busy={mutator.busy} {saved} testid="settings-save-bar" />
		</form>
	{/if}
</section>

<style>
	.lead-settings form {
		display: grid;
		gap: var(--space-3);
		justify-items: stretch;
	}
	.intro {
		margin: 0;
		color: var(--text-2);
	}
	.rows {
		display: grid;
	}
	.lead-settings form :global(.save-bar) {
		justify-self: stretch;
		width: 100%;
	}
	.h {
		margin: var(--space-4) 0 0;
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.bad {
		margin: 0;
		color: var(--danger);
	}
	.muted {
		color: var(--text-2);
	}
</style>
