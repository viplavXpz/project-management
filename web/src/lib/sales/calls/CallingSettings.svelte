<script lang="ts">
	/**
	 * Calling setup (design §8.1, §8.3, §8.7), for holders of `sales.calling_admin`: each rep with
	 * a switch, "Set up" (creates the rep at Exotel, browser only), their mobile for missed
	 * incoming calls; then the countries browser calling is on for, how long recordings are kept
	 * and the incoming ring order.
	 */
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import Field from '$lib/ui/Field.svelte';
	import { missingLine } from '../settings/calling-missing';
	import SettingsFoot from '../settings/SettingsFoot.svelte';
	import UnitBox from '../settings/UnitBox.svelte';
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
	let countries = $state('');
	let error = $state<string | null>(null);
	let busy = $state<string | null>(null);
	const missing = $derived(missingLine(settings?.missing_on_server));
	let mobiles = $state<Record<string, string>>({});

	onMount(async () => {
		if (!allowed) return;
		const [u, s] = await Promise.all([callingUsers(), getCallingSettings()]);
		reps = u;
		settings = s;
		countries = s?.countries.join(', ') ?? '';
		mobiles = Object.fromEntries((u ?? []).map((r) => [r.user_id, r.mobile ?? '']));
	});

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

	async function saveSettings(e: SubmitEvent) {
		e.preventDefault();
		if (!settings) return;
		const next: CallingSettings = {
			...settings,
			countries: countries
				.split(',')
				.map((c) => c.trim())
				.filter((c) => c !== '')
				.map((c) => (c.startsWith('+') ? c : `+${c}`))
		};
		const res = await putCallingSettings(next);
		if (res.saved) {
			settings = res.saved;
			countries = res.saved.countries.join(', ');
			error = null;
			toast('Saved');
		} else error = res.message ?? 'Not saved.';
	}
</script>

{#if allowed && reps && settings}
	<section class="section" aria-label="Calling" data-testid="calling-settings">
		{#if missing}<p class="missing" role="status" data-testid="calling-missing">{missing}</p>{/if}
		<ul class="reps">
			{#each reps as r (r.user_id)}
				<li class="rep">
					<span class="name">{r.name}</span>
					{#if r.provisioned}
						<label class="switch">
							<input
								type="checkbox"
								class="switch"
								role="switch"
								checked={r.enabled}
								disabled={busy === r.user_id}
								onchange={(e) => save(r, e.currentTarget.checked)}
							/>
							Calling on
						</label>
						<input
							class="input mobile"
							type="tel"
							placeholder="Mobile for missed calls"
							aria-label={`${r.name}'s mobile`}
							bind:value={mobiles[r.user_id]}
							onchange={() => save(r, r.enabled)}
						/>
						<span class="state">{r.enabled ? (r.ready ? 'Ready' : 'Offline') : 'Off'}</span>
					{:else}
						<button type="button" class="btn quiet small" disabled={busy === r.user_id} onclick={() => setUp(r)}>Set up</button>
						<span class="state">Not set up</span>
					{/if}
					{#if r.warning}<span class="warning">{r.warning}</span>{/if}
				</li>
			{:else}
				<li class="state">No reps yet.</li>
			{/each}
		</ul>

		<form onsubmit={saveSettings} class="form">
			<Field label="Countries for calling in the browser" hint="Other numbers use the rep's own phone" {error}>
				{#snippet children(a)}<input class="input" bind:value={countries} {...a.input} />{/snippet}
			</Field>
			<Field label="Keep recordings for" width="date">
				{#snippet children(a)}<UnitBox unit={settings!.retention_months === 1 ? 'month' : 'months'} min={1} max={120} bind:value={settings!.retention_months} {...a.input} data-testid="calling-retention" />{/snippet}
			</Field>
			<Field label="The owner's browser rings for" width="date">
				{#snippet children(a)}<UnitBox unit="seconds" min={5} max={120} bind:value={settings!.ring.owner_seconds} {...a.input} data-testid="calling-ring-owner" />{/snippet}
			</Field>
			<Field label="Each other rep's browser rings for" width="date">
				{#snippet children(a)}<UnitBox unit="seconds" min={5} max={120} bind:value={settings!.ring.other_seconds} {...a.input} data-testid="calling-ring-other" />{/snippet}
			</Field>
			<Field label="Other ready reps to ring" width="date">
				{#snippet children(a)}<UnitBox unit={settings!.ring.others === 1 ? 'rep' : 'reps'} min={0} max={10} bind:value={settings!.ring.others} {...a.input} data-testid="calling-ring-others" />{/snippet}
			</Field>
			<SettingsFoot><button type="submit" class="btn">Save</button></SettingsFoot>
		</form>
	</section>
{/if}

<style>
	.missing {
		margin: 0 0 var(--space-4);
		color: var(--warning);
	}
	.reps {
		list-style: none;
		margin: 0 0 var(--space-6);
		padding: 0;
	}
	.rep {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-3);
		min-height: var(--row);
		border-bottom: 1px solid var(--border);
	}
	.name {
		font: var(--t-strong);
		min-width: 10rem;
	}
	.mobile {
		max-width: 14rem;
	}
	.state,
	.warning {
		font: var(--t-label);
		color: var(--text-2);
	}
	.warning {
		color: var(--warning);
	}
	.form {
		display: grid;
		gap: var(--space-4);
		max-width: 360px;
	}
</style>
