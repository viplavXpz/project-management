<!--
	The project's settings on its page, in Create's words: how review rounds are counted and how
	many, who sends feedback, who shares with the client, QC, the kind of project and the
	watermark. One line each; "Change" opens the fields, and shows only the ones this reader may
	change today (the server decides the same). Also: Review rounds and Client delays open their
	side panels through the page.

	Props:
	  project       `data.project`
	  can           `data.can`
	  previewing    `data.previewing`: nothing changes
	  offerCompany  the plan was never sent: the client company may still be changed (`!plan.ever_sent`)
	  watermark     `data.watermark`: whether it is on; null when this reader may not change it
	  onrounds      opens the Review rounds panel (button "See the rounds"); left out: no button
	  delays        how many client delays are on record; null when this reader may not see them
	  ondelays      opens the Client delays panel ("See or add one")
	  onsaved       something was saved; the page's data reloads by itself
	  dirty         bindable: a field has an unsaved change
	Call `reveal()` (bind:this) to scroll to Settings and open it; `opensSettings(url.searchParams.get('open'))`
	says when an old address (?open=details, sharing, media) means that.
-->
<script module lang="ts">
	export { opensSettings } from './settings-part';
</script>

<script lang="ts">
	import { tick } from 'svelte';
	import type { StudioProject } from '$lib/project/types';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import DetailsPanel from './DetailsPanel.svelte';
	import MediaPanel from './MediaPanel.svelte';
	import SharingSettings from './SharingSettings.svelte';
	import { projectSettingLines, settingLabel, settingsRights } from './settings-part';

	let {
		project,
		can,
		previewing,
		offerCompany,
		watermark,
		onrounds,
		delays = null,
		ondelays,
		onsaved,
		dirty = $bindable(false)
	}: {
		project: StudioProject;
		can: string[];
		previewing: boolean;
		offerCompany: boolean;
		watermark: boolean | null;
		onrounds?: () => void;
		delays?: number | null;
		ondelays?: () => void;
		onsaved?: () => void;
		dirty?: boolean;
	} = $props();

	const uid = $props.id();
	const formId = `settings-form-${uid}`;
	let open = $state(false);
	let root = $state<HTMLElement>();

	const rights = $derived(settingsRights(can, previewing));
	const lines = $derived(projectSettingLines(project, watermark, rights));
	const mayChange = $derived(rights.project || rights.sharing || rights.watermark);

	/** Scroll to Settings and open its fields (the old `?open=details`, `sharing` and `media`). */
	export async function reveal() {
		if (mayChange) open = true;
		await tick();
		root?.scrollIntoView({ block: 'start' });
		root?.focus({ preventScroll: true });
	}
	function done() {
		onsaved?.();
	}
	/** "Done" closes the fields: what is typed and not saved is asked about first. */
	async function toggle() {
		if (
			open &&
			dirty &&
			!(await confirmAction({
				title: 'Close without saving?',
				body: 'What you typed here is not saved yet.',
				confirmLabel: 'Close without saving',
				cancelLabel: 'Keep editing',
				danger: true
			}))
		)
			return;
		open = !open;
	}
	$effect(() => {
		if (!open) dirty = false;
	});
</script>

<section class="part" id="settings" aria-labelledby="settings-h" tabindex="-1" bind:this={root} data-testid="project-settings">
	<div class="part-head">
		<h2 id="settings-h">Settings</h2>
		{#if mayChange}
			<button type="button" class="btn quiet small" aria-expanded={open} aria-controls="settings-fields-{uid}" onclick={() => void toggle()}>
				{open ? 'Done' : 'Change'}<span class="sr-only">{' the settings'}</span>
			</button>
		{/if}
	</div>
	<!-- svelte-ignore a11y_no_redundant_roles -->
	<ul role="list" aria-label="Settings">
		{#each lines as l (l.key)}
			<li data-setting={l.key} data-editable={l.editable ? 'true' : 'false'}>
				<span class="what">{settingLabel(l.key)}</span>
				<span>{l.text}</span>
				{#if l.key === 'round_limit' && onrounds}<button type="button" class="btn quiet small" onclick={onrounds}>See the rounds</button>{/if}
			</li>
		{/each}
		{#if delays !== null && ondelays}
			<li data-setting="delays">
				<span class="what">Client delays</span>
				<span>{delays === 0 ? 'None on record' : `${delays} on record`}</span>
				<button type="button" class="btn quiet small" onclick={ondelays}>See or add one<span class="sr-only"> of the client delays</span></button>
			</li>
		{/if}
	</ul>
	{#if open && mayChange}
		<div class="fields" id="settings-fields-{uid}">
			{#if rights.project}
				<DetailsPanel {project} {formId} {offerCompany} bind:dirty onsaved={done} />
				<div><button type="submit" form={formId} class="btn quiet small">Save these settings</button></div>
			{/if}
			{#if rights.sharing}
				<SharingSettings projectId={project.id} shareBy={project.share_by} qcRequired={project.qc_required} archived={project.archived} onsaved={done} />
			{/if}
			{#if rights.watermark}
				<MediaPanel projectId={project.id} {can} initial={watermark} onsaved={done} />
			{/if}
		</div>
	{/if}
</section>

<style>
	.part {
		display: grid;
		gap: var(--space-3);
		min-width: 0;
		margin: 0 0 var(--space-6);
		scroll-margin-top: calc(var(--top) + var(--space-4));
	}
	.part:focus {
		outline: none;
	}
	.part-head {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--space-3);
	}
	h2 {
		margin: 0;
		font: var(--t-head);
		color: var(--text-strong);
	}
	ul {
		margin: 0;
		padding: 0;
		list-style: none;
		border-top: 1px solid var(--border);
	}
	li {
		display: grid;
		grid-template-columns: 11rem minmax(0, 1fr) auto;
		align-items: center;
		gap: 0 var(--space-4);
		min-height: var(--row-dense);
		padding: var(--space-1) 0;
		border-bottom: 1px solid var(--border);
		color: var(--text-strong);
	}
	.what {
		font: var(--t-label);
		color: var(--text-2);
	}
	@media (max-width: 767px) {
		li {
			grid-template-columns: minmax(0, 1fr) auto;
			padding: var(--space-2) 0;
		}
		li > span {
			grid-column: 1;
		}
		li > .btn {
			grid-area: 1 / 2 / 3;
		}
	}
	.fields {
		display: grid;
		gap: var(--space-4);
		max-width: 32rem;
	}
</style>
