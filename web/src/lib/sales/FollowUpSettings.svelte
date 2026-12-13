<script lang="ts">
	/**
	 * Sales settings section: the follow-ups (the sales lead, Dec 2026). How many hours "Later
	 * today" puts a call-back ahead, the WhatsApp template sent after the brochure, and who closes
	 * deals after a meeting (nobody: leads stay with their rep).
	 */
	import { api, sendJson } from '$lib/api/client';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { isDirty, snapshot } from './settings/dirty';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { NOBODY, closerBody, closerOptions, hoursProblem, templateOptions } from './followups';

	interface Settings {
		later_today_hours: number;
		whatsapp_template: string;
		closer_id: string | null;
	}
	interface Template {
		name: string;
		label: string;
		active: boolean;
	}
	interface Rep {
		user_id: string;
		name: string;
		is_lead: boolean;
	}

	let hours = $state(3);
	let template = $state('');
	let closer = $state(NOBODY);
	let templates = $state<Template[]>([]);
	let reps = $state<Rep[]>([]);
	let loaded = $state(false);
	let failed = $state(false);
	let baseline = $state<string | null>(null);
	let message = $state('');
	let attempt = $state(0);
	const mutator = createMutator();

	function show(s: Settings) {
		hours = s.later_today_hours;
		template = s.whatsapp_template;
		closer = s.closer_id ?? NOBODY;
		baseline = snapshot(values());
	}

	const values = () => [Number(hours), template, closer];
	/** Whether the follow-up form differs from what is saved (the page's one Save asks). */
	export const changed = () => isDirty(values(), baseline);

	$effect(() => {
		void (async () => {
			try {
				const [s, t, r] = await Promise.all([
					api(fetch, '/api/sales/settings/follow-ups'),
					api(fetch, '/api/sales/whatsapp/templates'),
					api(fetch, '/api/sales/reps')
				]);
				if (!s.ok) {
					failed = true;
					return;
				}
				show((await s.json()) as Settings);
				templates = t.ok ? ((await t.json()) as { templates: Template[] }).templates : [];
				reps = r.ok ? ((await r.json()) as { reps: Rep[] }).reps : [];
				loaded = true;
			} catch {
				failed = true;
			}
		})();
	});

	const hoursHint = $derived(hoursProblem(Number(hours)));

	/** Saves the follow-up form; true when saved. The page's one Save calls it. */
	export async function save(): Promise<boolean> {
		message = '';
		if (hoursHint) {
			message = hoursHint;
			attempt++;
			return false;
		}
		const body = { later_today_hours: Number(hours), whatsapp_template: template, closer_id: closerBody(closer) };
		const result = await mutator.run<Settings>(() => sendJson(fetch, 'PUT', '/api/sales/settings/follow-ups', body), {
			done: 'Follow-up settings saved',
			invalidate: false,
			messages: {
				later_today_out_of_range: 'Use 1 to 8 hours.',
				unknown_template: 'Choose a WhatsApp template that is switched on.',
				closer_not_in_sales: 'Choose someone who works in sales.'
			},
			onOk: (data) => {
				if (data) show(data);
			}
		});
		message = messageOf(result);
		if (result.status === 'error') attempt++;
		else baseline = snapshot(values());
		return result.status !== 'error';
	}
</script>

<section aria-labelledby="follow-up-settings-h" class="follow-ups" data-testid="follow-up-settings">
	<h2 id="follow-up-settings-h" class="title">After a call</h2>
	{#if failed}
		<p class="muted">The follow-up settings could not be loaded.</p>
	{:else if loaded}
		<form class="ui-form" onsubmit={(e) => { e.preventDefault(); void save(); }} novalidate aria-label="Follow-up settings">
			<Field label="“Later today” calls back after this many hours" hint="1 to 8. Past the rep's working hours, it is the next working morning." width="date">
				{#snippet children(a)}<input class="input" type="number" min="1" max="8" bind:value={hours} {...a.input} data-testid="later-today-hours" />{/snippet}
			</Field>
			<div class="pick">
				<label class="label" for="follow-up-template">WhatsApp sent after the brochure</label>
				<Select id="follow-up-template" bind:value={template} options={templateOptions(templates, template)} testid="follow-up-template" />
			</div>
			<h3 class="sub">After a meeting</h3>
			<div class="pick">
				<label class="label" for="follow-up-closer">Closes deals after a meeting</label>
				<Select id="follow-up-closer" bind:value={closer} options={closerOptions(reps)} testid="follow-up-closer" />
				<p class="muted">At “Discovery call done”, the lead and their company go to this person. Who booked the meeting stays on the lead and keeps the credit. A change applies from the next time a lead reaches “Discovery call done”.</p>
			</div>
			<FormMessage {message} {attempt} />
		</form>
	{/if}
</section>

<style>
	.follow-ups {
		margin-top: var(--space-8, 2.5rem);
		padding-top: var(--space-6);
		border-top: 1px solid var(--border);
	}
	.title {
		margin: 0 0 var(--space-4);
		font: var(--t-strong);
	}
	.sub {
		margin: var(--space-3) 0 0;
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.pick {
		display: grid;
		gap: var(--space-1);
		max-width: 28rem;
	}
	.label {
		font: var(--t-label);
	}
	.muted {
		margin: 0;
		color: var(--text-2);
	}
</style>
