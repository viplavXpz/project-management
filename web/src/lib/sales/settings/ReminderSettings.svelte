<script lang="ts">
	/**
	 * Settings > Sales > Meeting reminders: what a lead is sent before a meeting, when, and on
	 * which channel. The sales manager's to set; reps do not change it per meeting. A form page
	 * (ruling 1.2): nothing saves until the Save bar at the foot.
	 */
	// Unsaved changes (1.1): SaveBar registers the shared guard.
	import { timeOptions } from '$lib/admin/hours';
	import { api, sendJson } from '$lib/api/client';
	import type { components } from '$lib/api/schema';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import SaveBar from '$lib/ui/SaveBar.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { isDirty, snapshot } from './dirty';
	import { fromRow, MAX_REMINDERS, newRow, rowProblem, toRow, UNITS, whatsappLine, type ReminderRow, type Unit } from './reminders';
	import { BOTH_ONLY, TEMPLATE_MUST_BE_BOTH } from '../followups';
	import UnitBox from './UnitBox.svelte';

	type Settings = components['schemas']['MeetingReminderSettings'];

	let rows = $state<ReminderRow[]>([]);
	let templates = $state<Settings['email_templates']>([]);
	let whatsapp = $state('ready');
	let baseline = $state<string | null>(null);
	let failed = $state(false);
	let saved = $state(false);
	let tried = $state(false);
	let message = $state('');
	const mutator = createMutator();

	const dirty = $derived(isDirty($state.snapshot(rows), baseline));
	$effect(() => {
		if (dirty) saved = false;
	});

	function show(s: Settings) {
		rows = s.reminders.map(toRow);
		templates = s.email_templates;
		whatsapp = s.whatsapp;
		baseline = snapshot($state.snapshot(rows));
		tried = false;
	}

	$effect(() => {
		void (async () => {
			try {
				const res = await api(fetch, '/api/sales/settings/meeting-reminders');
				if (res.ok) show((await res.json()) as Settings);
				else failed = true;
			} catch {
				failed = true;
			}
		})();
	});

	const usualTemplate = $derived(templates.find((t) => t.name === 'Meeting reminder')?.id ?? templates[0]?.id ?? '');
	// Reminders go to leads of both markets (22 Dec 2026): only email templates marked Both are
	// offered. Each template's market comes from the email templates (absent: both).
	let markets = $state<Record<string, string>>({});
	$effect(() => {
		void api(fetch, '/api/sales/email/templates')
			.then(async (r) => {
				if (!r.ok) return;
				const rows = (await r.json()) as { id: string; market?: string | null }[];
				markets = Object.fromEntries(rows.map((t) => [t.id, t.market ?? 'both']));
			})
			.catch(() => {});
	});
	const both = (id: string) => (markets[id] ?? 'both') === 'both';
	const templateOptions = (chosen: string) => {
		const options = templates.filter((t) => both(t.id) || t.id === chosen).map((t) => ({ value: t.id, label: both(t.id) ? t.name : `${t.name} (one market only)` }));
		return chosen && !templates.some((t) => t.id === chosen) ? [...options, { value: chosen, label: 'A template that is switched off' }] : options;
	};

	async function save(event?: SubmitEvent) {
		event?.preventDefault();
		if (!dirty) return;
		message = '';
		tried = true;
		if (rows.some((r) => rowProblem(r))) {
			message = 'Check the reminders marked below.';
			return;
		}
		saved = false;
		const body = { reminders: rows.map(fromRow) };
		const result = await mutator.run<Settings>(() => sendJson(fetch, 'PUT', '/api/sales/settings/meeting-reminders', body), {
			done: 'Meeting reminders saved',
			invalidate: false,
			messages: { unknown_template: 'Choose an email template from the list.', template_must_be_both: TEMPLATE_MUST_BE_BOTH, too_many_reminders: `Up to ${MAX_REMINDERS} reminders.` },
			onOk: (data) => {
				if (data) show(data);
				saved = true;
			}
		});
		message = messageOf(result);
	}
</script>

<section aria-label="Meeting reminders" class="reminder-settings" data-testid="reminder-settings">
	{#if failed}
		<p class="muted">These settings could not be loaded. Reload the page.</p>
	{:else if baseline !== null}
		<form onsubmit={save} novalidate>
			<p class="muted">When a meeting is booked, the lead gets these before it. Times are the lead's own. A reminder whose time has already passed is not sent. Reps are not sent anything: the meeting is in their calendar. {BOTH_ONLY}</p>
			{#if whatsappLine(whatsapp)}<p class="muted" role="status" data-testid="reminder-whatsapp">{whatsappLine(whatsapp)}</p>{/if}
			<FormMessage {message} />
			{#if rows.length === 0}<EmptyState line="No reminders. Leads are not reminded of meetings." />{/if}
			<ul class="list">
				{#each rows as row, i (row.id)}
					{@const problem = tried ? rowProblem(row) : null}
					<li class="reminder" data-testid="reminder-row">
						<div class="line">
							<label class="check"><input type="checkbox" class="switch" role="switch" bind:checked={row.on} aria-label={`Reminder ${i + 1} is on`} data-testid="reminder-on" /> On</label>
							<UnitBox bind:value={row.amount} min={0} aria-label={`Reminder ${i + 1}: how long before`} data-testid="reminder-amount" />
							<div class="pick">
								<Select label={`Reminder ${i + 1}: days, hours or minutes`} value={row.unit} options={UNITS} onValueChange={(v) => (row.unit = v as Unit)} testid="reminder-unit" />
							</div>
							{#if row.unit === 'days'}
								<span aria-hidden="true">at</span>
								<div class="pick">
									<Select label={`Reminder ${i + 1}: at what time`} bind:value={row.time} options={timeOptions([row.time])} testid="reminder-time" />
								</div>
							{/if}
							<button type="button" class="btn text small" onclick={() => (rows = rows.filter((_, j) => j !== i))} data-testid="reminder-remove">Remove</button>
						</div>
						<div class="line">
							<label class="check"><input type="checkbox" bind:checked={row.whatsapp} data-testid="reminder-whatsapp-on" /> WhatsApp</label>
							<label class="check"><input type="checkbox" bind:checked={row.email} data-testid="reminder-email-on" /> Email</label>
							{#if row.email}
								<span class="muted">Email text</span>
								<div class="template">
									<Select label={`Reminder ${i + 1}: email text`} bind:value={row.template} options={templateOptions(row.template)} placeholder="Choose a template" testid="reminder-template" />
								</div>
							{/if}
						</div>
						{#if problem}<p class="err" role="alert">{problem}</p>{/if}
					</li>
				{/each}
			</ul>
			<p><button type="button" class="btn quiet small" onclick={() => rows.push(newRow(usualTemplate))} disabled={rows.length >= MAX_REMINDERS} data-testid="reminder-add">Add a reminder</button></p>
			<p class="muted">The email texts are under Email templates. Saving also updates reminders still to go for meetings already booked.</p>
			<SaveBar {dirty} busy={mutator.busy} {saved} testid="settings-save-bar" />
		</form>
	{/if}
</section>

<style>
	form {
		display: grid;
		gap: var(--space-3);
	}
	p {
		margin: 0;
	}
	.muted {
		color: var(--text-2);
	}
	.err {
		color: var(--danger);
	}
	.list {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.reminder {
		display: grid;
		gap: var(--space-2);
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
	}
	.line {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
	}
	.pick {
		min-width: 9rem;
	}
	.template {
		min-width: 14rem;
	}
</style>
