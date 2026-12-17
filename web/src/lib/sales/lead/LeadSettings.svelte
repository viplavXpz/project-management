<script lang="ts">
	/**
	 * Settings > Sales > Flags and warnings (was "Team board"): when the Team page flags a rep and
	 * when it warns about running out of leads. A form page (ruling 1.2): nothing saves until the
	 * Save bar at the foot.
	 */
	// Unsaved changes (1.1): lane E's SaveBar registers the shared guard, so this page has none of its own.
	import { api, sendJson } from '$lib/api/client';
	import SaveBar from '$lib/ui/SaveBar.svelte';
	import UnitBox from '../settings/UnitBox.svelte';
	import SettingRow from '../settings/SettingRow.svelte';
	import { flagPreview, rangeProblem } from '../settings/words';
	import { isDirty, snapshot } from '../settings/dirty';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { fromForm, toForm, SETTINGS_MESSAGES, type SettingsForm } from './settings';

	type Settings = Parameters<typeof toForm>[0];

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
		form
			? {
					callsBehind: rangeProblem(form.callsBehind, 1, 100),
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
			done: 'Flags and warnings saved',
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

<section aria-label="Flags and warnings" class="lead-settings" data-testid="lead-settings">
	{#if failed}
		<p class="muted">These settings could not be loaded.</p>
	{:else if form}
		<form onsubmit={save} novalidate>
			{#if preview}<p class="intro">{preview}</p>{/if}
			<h2 class="h">Flag a rep</h2>
			<div class="rows" data-testid="rule-calls">
				<SettingRow label="Behind on calls when under" hint="As a percent of the people they should have called by this hour, 1 to 100. Not before 5 are expected." error={problems?.callsBehind || null}>
					{#snippet children(a)}<UnitBox unit="% of expected" bind:value={form!.callsBehind} min={1} max={100} {...a.input} data-testid="board-calls-behind" />{/snippet}
				</SettingRow>
			</div>
			<div class="rows" data-testid="rule-pickup">
				<SettingRow label="Pick-up rate below" hint="As a percent of the team's pick-up rate, 1 to 100. A rate of 100 % would flag nearly everyone." error={problems?.pickupPercent || null}>
					{#snippet children(a)}<UnitBox unit="%" bind:value={form!.pickupPercent} min={1} max={100} {...a.input} data-testid="board-pickup-percent" />{/snippet}
				</SettingRow>
				<SettingRow label="Measured over the last" hint="1 to 14 working days." error={problems?.pickupDays || null}>
					{#snippet children(a)}<UnitBox unit="working days" bind:value={form!.pickupDays} min={1} max={14} {...a.input} data-testid="board-pickup-days" />{/snippet}
				</SettingRow>
				<SettingRow label="Once they have made at least" hint="Fewest calls in that time before a rep can be flagged for the pick-up rate." error={problems?.pickupMinDials || null}>
					{#snippet children(a)}<UnitBox unit="calls" bind:value={form!.pickupMinDials} min={0} {...a.input} data-testid="board-pickup-dials" />{/snippet}
				</SettingRow>
			</div>
			<div class="rows" data-testid="rule-late">
				<SettingRow label="Flag a rep with more than" hint="Late next actions before a rep is flagged." error={problems?.lateFollowUps || null}>
					{#snippet children(a)}<UnitBox unit="late next actions" bind:value={form!.lateFollowUps} min={0} {...a.input} data-testid="board-late" />{/snippet}
				</SettingRow>
			</div>
			<h2 class="h">Warn the team</h2>
			<div class="rows" data-testid="rule-fresh">
				<SettingRow label="Warn when fresh leads cover fewer than" hint="1 to 60 working days." error={problems?.freshDays || null}>
					{#snippet children(a)}<UnitBox unit="working days" bind:value={form!.freshDays} min={1} max={60} {...a.input} data-testid="board-fresh" />{/snippet}
				</SettingRow>
			</div>
			{#if anyProblem}<p class="bad" role="alert">{anyProblem}</p>{/if}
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
