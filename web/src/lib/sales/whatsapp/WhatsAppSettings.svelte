<script lang="ts">
	/**
	 * Sales settings, WhatsApp section (design §8.4): the templates the team may send, and how the
	 * number is doing. A template must already be approved by WhatsApp: the name here is its exact
	 * name there. Only the sales lead reaches this (the settings page).
	 */
	import { onMount } from 'svelte';
	import { api, sendJson } from '$lib/api/client';
	import Select from '$lib/ui/Select.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { blankTemplate, FIELD_LABEL, FIELDS, healthLine, healthWarns, templateProblem } from './settings';
	import type { NumberHealth, WaTemplate, WaTemplates } from './types';
	import SettingsFoot from '../settings/SettingsFoot.svelte';

	let templates = $state<WaTemplate[]>([]);
	let health = $state<NumberHealth>({ rating: null, checked_at: null });
	let loaded = $state(false);
	let failed = $state(false);
	let saving = $state(false);
	let shown = $state(false);

	const problems = $derived(templates.map((t) => templateProblem(t, templates)));
	const valid = $derived(problems.every((p) => p === null));

	async function load() {
		try {
			const res = await api(fetch, '/api/sales/whatsapp/templates');
			if (!res.ok) throw new Error('templates');
			const t = (await res.json()) as WaTemplates;
			templates = t.templates;
			health = t.number_health;
			failed = false;
		} catch {
			failed = true;
		} finally {
			loaded = true;
		}
	}

	onMount(() => void load());

	function addField(t: WaTemplate) {
		if (t.params.length >= 8) return;
		t.params = [...t.params, 'first_name'];
		if (t.param_names.length) t.param_names = [...t.param_names, ''];
	}

	function removeField(t: WaTemplate, i: number) {
		t.params = t.params.filter((_, j) => j !== i);
		t.param_names = t.param_names.filter((_, j) => j !== i);
	}

	function named(t: WaTemplate, on: boolean) {
		t.param_names = on ? t.params.map(() => '') : [];
	}

	async function save() {
		shown = true;
		if (!valid || saving) return;
		saving = true;
		try {
			const res = await sendJson(fetch, 'PUT', '/api/sales/whatsapp/templates', { templates });
			if (!res.ok) throw new Error('save');
			const t = (await res.json()) as WaTemplates;
			templates = t.templates;
			health = t.number_health;
			shown = false;
			toast('Saved');
		} catch {
			toast('We could not save the templates. Try again.', 'error');
		} finally {
			saving = false;
		}
	}
</script>

<section class="wa-settings" aria-labelledby="wa-settings-h" data-testid="wa-settings">
	<h2 id="wa-settings-h">WhatsApp</h2>
	<p class="health" class:warn={healthWarns(health)} role="status">{healthLine(health)}</p>

	{#if !loaded}
		<p class="muted" role="status">Loading…</p>
	{:else if failed}
		<p class="muted" role="alert">We could not load the templates. <button type="button" class="btn text small" onclick={load}>Try again</button></p>
	{:else}
		<p class="muted">Templates are written and approved in WhatsApp first. Add one here with its exact name to let the team send it.</p>
		{#each templates as t, i (i)}
			<fieldset class="tpl">
				<legend>{t.label || 'New template'}</legend>
				<div class="grid">
					<label>Name in WhatsApp<input class="input" bind:value={t.name} autocomplete="off" /></label>
					<label>Language<input class="input" bind:value={t.language} autocomplete="off" /></label>
					<label>What the team sees<input class="input" bind:value={t.label} /></label>
				</div>
				<label class="wide">What it says (for the team's eyes; use {'{first_name}'}, {'{company}'}, {'{rep_name}'})
					<textarea class="input" rows="2" bind:value={t.preview}></textarea>
				</label>
				<div class="fields">
					<p class="label">Fields, in order</p>
					{#each t.params as p, j (j)}
						<div class="field">
							<div class="pick">
								<Select label={`Field ${j + 1}`} bind:value={t.params[j]} options={FIELDS.map((f) => ({ value: f, label: FIELD_LABEL[f] }))} />
							</div>
							{#if t.param_names.length}
								<input class="input" aria-label={`WhatsApp name of field ${j + 1}`} placeholder="Name in WhatsApp" bind:value={t.param_names[j]} />
							{/if}
							<button type="button" class="btn text small" onclick={() => removeField(t, j)}>Remove field</button>
						</div>
					{/each}
					<div class="field">
						<button type="button" class="btn quiet small" onclick={() => addField(t)} disabled={t.params.length >= 8}>Add a field</button>
						<label class="check"><input type="checkbox" class="switch" role="switch" checked={t.param_names.length > 0} onchange={(e) => named(t, e.currentTarget.checked)} /> The template names its fields</label>
					</div>
				</div>
				<div class="foot">
					<label class="check"><input type="checkbox" class="switch" role="switch" bind:checked={t.active} /> The team can send it</label>
					<button type="button" class="btn text small" onclick={() => (templates = templates.filter((_, j) => j !== i))}>Remove template</button>
				</div>
				{#if shown && problems[i]}<p class="problem" role="alert">{problems[i]}</p>{/if}
			</fieldset>
		{/each}
		<SettingsFoot>
			<button type="button" class="btn quiet" onclick={() => (templates = [...templates, blankTemplate()])}>Add a template</button>
			<button type="button" class="btn" disabled={saving} onclick={save} data-testid="wa-settings-save">{saving ? 'Saving…' : 'Save'}</button>
		</SettingsFoot>
	{/if}
</section>

<style>
	.wa-settings {
		display: grid;
		gap: var(--space-3);
	}
	h2 {
		margin: 0;
		font: var(--t-head);
		color: var(--text-strong);
	}
	p {
		margin: 0;
	}
	.warn {
		color: var(--warning);
	}
	.tpl {
		display: grid;
		gap: var(--space-3);
		padding: var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
	}
	.grid {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(12rem, 1fr));
		gap: var(--space-3);
	}
	label {
		display: grid;
		gap: var(--space-1);
		font: var(--t-label);
	}
	.pick {
		min-width: 10rem;
	}
	.field,
	.foot {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	.foot {
		justify-content: space-between;
	}
	.problem {
		color: var(--danger);
	}
</style>
