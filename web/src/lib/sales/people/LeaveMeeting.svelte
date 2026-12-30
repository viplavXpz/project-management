<script lang="ts">
	/** Leaving a meeting status with an invitation out: keep the meeting or cancel it. No default. */
	import { bookedMeetingText } from './meeting-guards';

	let { at, zone, choice = $bindable('') }: { at: string; zone: string; choice?: '' | 'keep' | 'cancel' } = $props();
	const name = $props.id();
</script>

<fieldset data-testid="leave-meeting">
	<legend>{bookedMeetingText(at, zone)}</legend>
	<!-- The server stops the lead's reminders once the status is not a meeting. -->
	<label><input type="radio" {name} value="keep" bind:group={choice} data-testid="leave-meeting-keep" /> Keep the meeting (reminders stop)</label>
	<label><input type="radio" {name} value="cancel" bind:group={choice} data-testid="leave-meeting-cancel" /> Cancel the meeting and tell the client</label>
</fieldset>

<style>
	fieldset {
		border: 0;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-2);
	}
	legend {
		padding: 0;
		margin-bottom: var(--space-2);
		color: var(--text-strong);
		font-weight: 600;
	}
</style>
