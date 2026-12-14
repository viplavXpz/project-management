<script lang="ts">
	/** Sales settings section: when the team board raises a flag, and the reasons offered when a lead is closed. */
	import { api, sendJson } from '$lib/api/client';
	import type { components } from '$lib/api/schema';
	import Field from '$lib/ui/Field.svelte';
	import SaveBar from '$lib/ui/SaveBar.svelte';
	import UnitBox from '../settings/UnitBox.svelte';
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

<section aria-label={part === 'board' ? 'Team board' : 'Closing reasons'} class="lead-settings" data-testid="lead-settings">
	{#if failed}
		<p class="muted">The team board settings could not be loaded.</p>
	{:else if form}
		<form onsubmit={save} novalidate class:wide={part === 'reasons'}>
			{#if part === 'board'}
			<p class="intro">These rules decide when the Team page flags a rep who is behind, and warns about running out of leads. {preview}</p>
			<h2 class="h">Flag a rep</h2>
			<div class="rules">
				<p class="rule" data-testid="rule-pickup">
					Flag a rep whose answer rate is below
					<UnitBox bind:value={form!.pickupPercent} min={1} max={100} aria-label="Answer rate, percent of the team average (1 to 100)" data-testid="board-pickup-percent" />
					<span class="nw">% of the team average,</span> measured over the last
					<UnitBox bind:value={form!.pickupDays} min={1} max={14} aria-label="Working days to look at (1 to 14)" data-testid="board-pickup-days" />
					<span class="nw">working days,</span> once they have made at least
					<UnitBox bind:value={form!.pickupMinDials} min={0} aria-label="Fewest calls before a rep is flagged" data-testid="board-pickup-dials" />
					<span class="nw">calls in that time.</span>
				</p>
				<p class="rule" data-testid="rule-late">
					Flag a rep with more than
					<UnitBox bind:value={form!.lateFollowUps} min={0} aria-label="Late follow-ups before a rep is flagged" data-testid="board-late" />
					<span class="nw">late follow-ups.</span>
				</p>
			</div>
			<h2 class="h">Warn the team</h2>
			<div class="rules">
				<p class="rule" data-testid="rule-fresh">
					Warn when fresh leads cover fewer than
					<UnitBox bind:value={form!.freshDays} min={1} max={60} aria-label="Working days fresh leads must cover (1 to 60)" data-testid="board-fresh" />
					<span class="nw">working days.</span>
				</p>
			</div>
			<p class="intro">Limits: answer rate 1 to 100 %, days 1 to 14 (fresh leads 1 to 60). A rate of 100 % would flag nearly everyone.</p>
			{#if anyProblem}<p class="bad" role="alert">{anyProblem}</p>{/if}
			{:else}
			<Field label="Reasons offered when a lead is closed" hint="One per line, 1 to 20 reasons. The order here is the order in the list. Removing or renaming a reason does not change leads already closed with it." width="full">
				{#snippet children(a)}<textarea class="input" rows="7" bind:value={form!.reasons} {...a.input}></textarea>{/snippet}
			</Field>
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
	.lead-settings form :global(.save-bar) {
		justify-self: stretch;
		width: 100%;
	}
	.h {
		margin: var(--space-2) 0 0;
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
