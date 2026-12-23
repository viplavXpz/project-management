<script lang="ts">
	/**
	 * Calling setup (design §8.1, §8.3, §8.7), for holders of `sales.calling_admin`: each rep with
	 * a switch, "Set up" (creates the rep at Exotel, browser only), their mobile for missed
	 * incoming calls; then the countries browser calling is on for, how long recordings are kept
	 * and the incoming ring order.
	 *
	 * A list page (ruling 1.2): every change saves at once. The ring times and how long recordings
	 * are kept are edited in a small dialog whose Save saves them, like a rep's day on Team.
	 */
	import Dialog from '$lib/ui/Dialog.svelte';
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import Field from '$lib/ui/Field.svelte';
	import { missingLine } from '../settings/calling-missing';
	import { countryChip, parseCountryCodes, rangeProblem, retentionWarning, ringChain } from '../settings/words';
	import UnitBox from '../settings/UnitBox.svelte';
	import SettingRow from '../settings/SettingRow.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import {
		callingUsers,
		getCallingSettings,
		provisionUser,
		putCallingSettings,
		setCallingUser,
		type CallingSettings,
		type CallingUser
	} from './api';

	const allowed = $derived(!!page.data.me?.sales_caps?.includes('sales.calling_admin'));

	let reps = $state<CallingUser[] | null>(null);
	let settings = $state<CallingSettings | null>(null);
	/** What the server holds, so a country saved at once never carries unsaved ring or recording edits with it. */
	let held = $state<CallingSettings | null>(null);
	let countryBusy = $state(false);
	let countries = $state<string[]>([]);
	let newCountry = $state('');
	let baseline = $state('');
	let saving = $state(false);
	let ringOpen = $state(false);
	let keptMonths = $state(12);
	let error = $state<string | null>(null);
	let saveError = $state<string | null>(null);
	let busy = $state<string | null>(null);
	const missing = $derived(missingLine(settings?.missing_on_server));
	let mobiles = $state<Record<string, string>>({});

	onMount(async () => {
		if (!allowed) return;
		const [u, s] = await Promise.all([callingUsers(), getCallingSettings()]);
		reps = u;
		settings = s;
		held = s ? { ...s, ring: { ...s.ring }, countries: [...s.countries] } : null;
		countries = s?.countries ?? [];
		keptMonths = s?.retention_months ?? 12;
		baseline = snap();
		mobiles = Object.fromEntries((u ?? []).map((r) => [r.user_id, r.mobile ?? '']));
	});

	// The countries save at once, so they are not part of what Save waits for.
	const snap = () => JSON.stringify([settings?.retention_months, settings?.ring]);
	const dirty = $derived(!!settings && baseline !== '' && snap() !== baseline);

	/** Opens the dialog on what the server holds (an earlier Cancel's edits are dropped). */
	function openRing() {
		if (held && settings) {
			settings.ring = { ...held.ring };
			settings.retention_months = held.retention_months;
			baseline = snap();
		}
		saveError = null;
		ringOpen = true;
	}
	const retentionNote = $derived(settings ? retentionWarning(keptMonths, Number(settings.retention_months)) : '');
	const problems = $derived(
		settings
			? [
					rangeProblem(settings.retention_months, 1, 36) && `Recordings: ${rangeProblem(settings.retention_months, 1, 36)}`,
					rangeProblem(settings.ring.owner_seconds, 5, 120) && `Owner's browser: ${rangeProblem(settings.ring.owner_seconds, 5, 120)}`,
					rangeProblem(settings.ring.other_seconds, 5, 120) && `Other reps: ${rangeProblem(settings.ring.other_seconds, 5, 120)}`,
					rangeProblem(settings.ring.others, 0, 10) && `Other reps to ring: ${rangeProblem(settings.ring.others, 0, 10)}`
				].filter(Boolean)
			: []
	);

	/** Saves the country list at once: the server's settings with the new list, nothing else. */
	async function saveCountries(next: string[]) {
		if (!held || countryBusy) return;
		countryBusy = true;
		const res = await putCallingSettings({ ...held, countries: next });
		countryBusy = false;
		if (res.saved) {
			held = res.saved;
			countries = res.saved.countries;
			if (settings) settings.countries = res.saved.countries;
			error = null;
			toast('Countries saved');
		} else error = res.message ?? 'Not saved.';
	}

	function addCountry() {
		const add = parseCountryCodes(newCountry).filter((c) => !countries.includes(c));
		newCountry = '';
		if (add.length) void saveCountries([...countries, ...add]);
	}

	function removeCountry(c: string) {
		void saveCountries(countries.filter((x) => x !== c));
	}

	/** The switch saves at once, like the countries. */
	async function saveAbroad(on: boolean, input: HTMLInputElement) {
		if (!held || countryBusy) return;
		countryBusy = true;
		const res = await putCallingSettings({ ...held, abroad: on });
		countryBusy = false;
		if (res.saved) {
			held = res.saved;
			if (settings) settings.abroad = res.saved.abroad;
			error = null;
			toast('Saved');
		} else {
			// The held value did not change, so put the switch back by hand.
			input.checked = !on;
			error = res.message ?? 'Not saved.';
		}
	}

	function replace(user: CallingUser) {
		reps = (reps ?? []).map((r) => (r.user_id === user.user_id ? user : r));
	}

	async function setUp(r: CallingUser) {
		busy = r.user_id;
		const res = await provisionUser(r.user_id);
		busy = null;
		if (res.user) {
			replace(res.user);
			toast(res.user.warning ?? `${r.name} is set up for calling`, res.user.warning ? 'warning' : 'ok');
		} else toast(res.message ?? 'The rep could not be set up.', 'error');
	}

	async function save(r: CallingUser, enabled: boolean) {
		busy = r.user_id;
		const res = await setCallingUser(r.user_id, { enabled, mobile: mobiles[r.user_id] ?? '' });
		busy = null;
		if (res.user) {
			replace(res.user);
			toast('Saved');
		} else toast(res.message ?? 'Not saved.', 'error');
	}

	async function saveSettings(e?: SubmitEvent) {
		e?.preventDefault();
		if (!settings || saving) return;
		if (!dirty) {
			ringOpen = false;
			return;
		}
		if (problems.length) {
			saveError = String(problems[0]);
			return;
		}
		saving = true;
		const next: CallingSettings = { ...settings, countries: [...countries] };
		const res = await putCallingSettings(next);
		saving = false;
		if (res.saved) {
			settings = res.saved;
			held = { ...res.saved, ring: { ...res.saved.ring }, countries: [...res.saved.countries] };
			countries = res.saved.countries;
			keptMonths = res.saved.retention_months;
			baseline = snap();
			saveError = null;
			ringOpen = false;
			toast('Saved');
		} else saveError = res.message ?? 'Not saved.';
	}
</script>

{#if allowed && reps && settings}
	<section class="section" aria-label="Calling" data-testid="calling-settings">
		{#if missing}<p class="missing" role="status" data-testid="calling-missing">{missing}</p>{/if}

		<h2 class="h">Each rep's phone</h2>
		<div class="rephead" aria-hidden="true"><span>Rep</span><span>Calling</span><span>Mobile for missed calls</span><span>Status</span></div>
		<ul class="reps">
			{#each reps as r (r.user_id)}
				<li class="rep">
					<span class="name">{r.name}</span>
					{#if r.provisioned}
						<label class="calling">
							<input
								type="checkbox"
								class="switch"
								role="switch"
								checked={r.enabled}
								disabled={busy === r.user_id}
								onchange={(e) => save(r, e.currentTarget.checked)}
							/>
							<span>Calling on</span>
						</label>
						<input
							class="input mobile"
							type="tel"
							placeholder="Mobile for missed calls"
							aria-label={`${r.name}'s mobile for missed calls`}
							bind:value={mobiles[r.user_id]}
							onchange={() => save(r, r.enabled)}
						/>
						<span class="state" class:ok={r.enabled && r.ready}>{r.enabled ? (r.ready ? 'Ready' : 'Offline: their browser is not open') : 'Calling is off'}</span>
					{:else}
						<span class="calling"><button type="button" class="btn quiet small" disabled={busy === r.user_id} onclick={() => setUp(r)}>Set up calling</button></span>
						<span class="mobile"></span>
						<span class="state notset">Not set up yet</span>
					{/if}
					{#if r.warning}<span class="warning">{r.warning}</span>{/if}
				</li>
			{:else}
				<li class="state">No reps yet.</li>
			{/each}
		</ul>

		<h2 class="h">Which countries can be called</h2>
		<div class="chips" role="list" aria-label="Countries for calling in the browser">
			{#each countries as c (c)}
				{@const off = held?.abroad === false && c !== '+91'}
				<span class="chip" class:off role="listitem">{countryChip(c)}{#if off}{' '}(off while calling abroad is off){/if}<button type="button" class="x" aria-label="Remove {countryChip(c)}" disabled={countryBusy} onclick={() => removeCountry(c)}>×</button></span>
			{:else}
				<span class="note">No country is on, so every call uses the rep's own phone.</span>
			{/each}
		</div>
		<div class="add">
			<Field label="Add a country">
				{#snippet children(a)}<input class="input" bind:value={newCountry} {...a.input} aria-describedby="country-hint" onkeydown={(e) => { if (e.key === 'Enter') { e.preventDefault(); addCountry(); } }} data-testid="calling-country-input" />{/snippet}
			</Field>
			<button type="button" class="btn quiet" disabled={countryBusy} onclick={addCountry}>Add</button>
		</div>
		<p class="note" id="country-hint">Type its calling code, such as 44 or +44. Numbers in other countries use the rep's own phone.</p>
		<label class="check">
			<input
				type="checkbox"
				class="switch"
				role="switch"
				checked={held?.abroad === true}
				disabled={countryBusy}
				onchange={(e) => saveAbroad(e.currentTarget.checked, e.currentTarget)}
				data-testid="calling-abroad"
			/>
			Call numbers abroad from the browser
		</label>
		{#if held?.abroad !== true}<p class="note" data-testid="calling-abroad-off">Off: numbers outside India get Call with your phone. Turn it on once Exotel international calling or a foreign number is set up.</p>{/if}
		{#if error}<p class="warning" role="alert">{error}</p>{/if}

		<h2 class="h">Incoming calls</h2>
		<p class="note" data-testid="calling-chain">{held ? ringChain(Number(held.ring.owner_seconds), Number(held.ring.other_seconds), Number(held.ring.others)) : ''}</p>
		<h2 class="h">Recordings</h2>
		<p class="note" data-testid="calling-kept">Kept for {held?.retention_months ?? settings.retention_months} {(held?.retention_months ?? settings.retention_months) === 1 ? 'month' : 'months'}, then deleted for good.</p>
		<p><button type="button" class="btn quiet small" onclick={openRing} data-testid="calling-ring-change">Change ring times and recordings…</button></p>
	</section>

	<Dialog bind:open={ringOpen} title="Ring times and recordings" size="lg">
		<form onsubmit={saveSettings} class="form ui-form" novalidate>
			<p class="note">{ringChain(Number(settings.ring.owner_seconds), Number(settings.ring.other_seconds), Number(settings.ring.others))}</p>
			<div class="rows">
				<SettingRow label="The lead's rep rings for" hint="5 to 120 seconds. The rep is the one the caller's lead belongs to.">
					{#snippet children(a)}<UnitBox unit="seconds" min={5} max={120} bind:value={settings!.ring.owner_seconds} {...a.input} data-testid="calling-ring-owner" />{/snippet}
				</SettingRow>
				<SettingRow label="Each other rep's browser rings for" hint="5 to 120 seconds.">
					{#snippet children(a)}<UnitBox unit="seconds" min={5} max={120} bind:value={settings!.ring.other_seconds} {...a.input} data-testid="calling-ring-other" />{/snippet}
				</SettingRow>
				<SettingRow label="Other ready reps to ring" hint="0 to 10, one after the other.">
					{#snippet children(a)}<UnitBox unit={settings!.ring.others === 1 ? 'rep' : 'reps'} min={0} max={10} bind:value={settings!.ring.others} {...a.input} data-testid="calling-ring-others" />{/snippet}
				</SettingRow>
				<SettingRow label="Keep recordings for" hint="1 to 36 months. Recordings older than this are deleted for good.">
					{#snippet children(a)}<UnitBox unit={settings!.retention_months === 1 ? 'month' : 'months'} min={1} max={36} bind:value={settings!.retention_months} {...a.input} data-testid="calling-retention" />{/snippet}
				</SettingRow>
			</div>
			{#if retentionNote}<p class="warning" role="alert" data-testid="calling-retention-warning">{retentionNote}</p>{/if}
			{#if saveError}<p class="warning" role="alert">{saveError}</p>{/if}
			<div class="ui-dialog__actions">
				<button type="button" class="btn quiet" onclick={() => (ringOpen = false)}>Cancel</button>
				<button type="submit" class="btn primary" aria-disabled={saving ? 'true' : undefined} data-testid="calling-ring-save">{saving ? 'Saving' : 'Save'}</button>
			</div>
		</form>
	</Dialog>
{/if}

<style>
	.missing {
		margin: 0 0 var(--space-4);
		color: var(--warning);
	}
	.h {
		margin: var(--space-4) 0 0;
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.note {
		margin: 0;
		color: var(--text-2);
	}
	/* A header row and the rep rows share one grid, so each column lines up. */
	.rephead,
	.rep {
		display: grid;
		grid-template-columns: minmax(8rem, 1fr) 11rem minmax(10rem, 14rem) minmax(8rem, 14rem);
		align-items: center;
		gap: var(--space-3);
	}
	.rephead {
		margin-top: var(--space-3);
		padding: 0 0 var(--space-1);
		border-bottom: 1px solid var(--border);
		font: var(--t-label);
		color: var(--text-2);
	}
	.reps {
		list-style: none;
		margin: 0 0 var(--space-6);
		padding: 0;
	}
	.rep {
		min-height: var(--row);
		border-bottom: 1px solid var(--border);
	}
	.name {
		font: var(--t-strong);
	}
	.calling {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
	}
	.mobile {
		max-width: 14rem;
	}
	.state,
	.warning {
		font: var(--t-label);
		color: var(--text-2);
	}
	.state.ok {
		color: var(--text-strong);
	}
	/* Not set up is plainly different from offline: a warning word, not the grey of "off". */
	.state.notset {
		color: var(--warning);
		font-weight: 600;
	}
	.warning {
		color: var(--warning);
		grid-column: 1 / -1;
	}
	p.warning {
		margin: 0;
	}
	.form {
		display: grid;
		gap: var(--space-3);
	}
	.rows {
		display: grid;
	}
	/* The country row: the box and its button on one line, the button level with the box (the hint is under the row). */
	.section {
		display: grid;
		gap: var(--space-3);
	}
	.section > .h {
		margin-top: var(--space-4);
	}
	.chips {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.chip {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		min-height: var(--hit);
		padding: 0 var(--space-1) 0 var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-round);
		background: var(--surface-2);
		color: var(--text-strong);
	}
	.chip.off {
		color: var(--text-2);
		border-style: dashed;
	}
	/* An icon-sized target: 32, 44 on touch (review 4.4). */
	.x {
		min-width: var(--hit-icon);
		min-height: var(--hit-icon);
		border: 0;
		border-radius: var(--radius-round);
		background: none;
		color: var(--text-2);
		cursor: pointer;
	}
	.x:focus-visible {
		outline: 2px solid var(--focus);
	}
	.add {
		display: flex;
		align-items: flex-end;
		gap: var(--space-2);
	}
	@media (max-width: 767px) {
		.rephead {
			display: none;
		}
		.rep {
			grid-template-columns: 1fr;
			gap: var(--space-2);
			padding: var(--space-3) 0;
		}
	}
</style>
