<script lang="ts">
	/** The day: the retry rule and each rep's day, then the follow-ups, under one Save at the foot
	 *  that saves whichever form changed (one request each; each form shows its own errors). */
	import DaySettings from '../day/DaySettings.svelte';
	import FollowUpSettings from '../FollowUpSettings.svelte';
	import { nothingToSave, saveChanged } from './dirty';
	import SettingsFoot from './SettingsFoot.svelte';

	let day = $state<{ changed: () => boolean; save: () => Promise<boolean> }>();
	let followUps = $state<{ changed: () => boolean; save: () => Promise<boolean> }>();
	let busy = $state(false);

	const parts = $derived(day && followUps ? [{ name: 'day', dirty: day.changed, save: day.save }, { name: 'follow-ups', dirty: followUps.changed, save: followUps.save }] : []);
	const idle = $derived(nothingToSave(parts));

	async function save() {
		if (busy || idle) return;
		busy = true;
		await saveChanged(parts);
		busy = false;
	}
</script>

<DaySettings bind:this={day} />
<FollowUpSettings bind:this={followUps} />
<SettingsFoot>
	{#if idle}<span class="reason" id="day-save-why">{idle}</span>{/if}
	<button type="button" class="btn" aria-disabled={busy || idle ? 'true' : undefined} aria-describedby={idle ? 'day-save-why' : undefined} onclick={save} data-testid="settings-save">{busy ? 'Saving' : 'Save'}</button>
</SettingsFoot>
