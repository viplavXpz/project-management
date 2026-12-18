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
	  ondelays      opens the Client delays panel (button "See or add one"); left out: no button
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
	import DetailsPanel from './DetailsPanel.svelte';
	import MediaPanel from './MediaPanel.svelte';
	import SharingSettings from './SharingSettings.svelte';
	import { projectSettingLines, settingsRights } from './settings-part';

	let {
		project,
		can,
		previewing,
		offerCompany,
		watermark,
		onrounds,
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
	$effect(() => {
		if (!open) dirty = false;
	});
</script>

<section class="part" id="settings" aria-labelledby="settings-h" tabindex="-1" bind:this={root} data-testid="project-settings">
	<div class="part-head">
		<h2 id="settings-h">Settings</h2>
		{#if mayChange}
			<button type="button" class="btn quiet small" aria-expanded={open} aria-controls="settings-fields-{uid}" onclick={() => (open = !open)}>
				{open ? 'Done' : 'Change'}<span class="sr-only">{' the settings'}</span>
			</button>
		{/if}
	</div>
	<ul aria-label="Settings">
		{#each lines as l (l.key)}
			<li data-setting={l.key} data-editable={l.editable ? 'true' : 'false'}>{l.text}</li>
		{/each}
	</ul>
	{#if onrounds || ondelays}
		<p class="links">
			{#if onrounds}<button type="button" class="btn quiet small" onclick={onrounds}>See the rounds</button>{/if}
			{#if ondelays}<button type="button" class="btn quiet small" onclick={ondelays}>Client delays: see or add one</button>{/if}
		</p>
	{/if}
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
		display: grid;
		gap: var(--space-1);
		margin: 0;
		padding: 0;
		list-style: none;
		color: var(--text-strong);
	}
	.links {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin: 0;
	}
	.fields {
		display: grid;
		gap: var(--space-4);
		max-width: 32rem;
	}
</style>
