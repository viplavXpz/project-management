<script lang="ts">
	/** The day: the retry rule and each rep's day, then the follow-ups, under one Save at the foot
	 *  that saves whichever form changed (one request each; each form shows its own errors). The
	 *  Save is the shared bar: grey "Nothing has changed", orange when something has, then "Saved".
	 *  A form page (ruling 1.2): each rep's own day moved to Settings > Team (7.7). */
	// Unsaved changes (1.1): lane E's SaveBar registers the shared guard, so this page has none of its own.
	import DaySettings from '../day/DaySettings.svelte';
	import FollowUpSettings from '../FollowUpSettings.svelte';
	import SaveBar from '$lib/ui/SaveBar.svelte';
	import { saveChanged } from './dirty';

	let day = $state<{ changed: () => boolean; save: () => Promise<boolean> }>();
	let followUps = $state<{ changed: () => boolean; save: () => Promise<boolean> }>();
	let busy = $state(false);
	let saved = $state(false);

	const parts = $derived(day && followUps ? [{ name: 'day', dirty: day.changed, save: day.save }, { name: 'follow-ups', dirty: followUps.changed, save: followUps.save }] : []);
	const dirty = $derived(parts.some((p) => p.dirty()));

	async function save() {
		if (busy || !dirty) return;
		busy = true;
		saved = false;
		const r = await saveChanged(parts);
		busy = false;
		saved = r.failed.length === 0 && r.saved.length > 0;
	}
</script>

<DaySettings bind:this={day} />
<FollowUpSettings bind:this={followUps} />
<SaveBar {dirty} {busy} {saved} onsave={save} testid="settings-save-bar" />
