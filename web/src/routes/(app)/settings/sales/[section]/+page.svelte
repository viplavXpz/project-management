<script lang="ts">
	/** One section of Sales settings; each is its lane's component (contract C6). */
	import CallingSettings from '$lib/sales/calls/CallingSettings.svelte';
	import DayPage from '$lib/sales/settings/DayPage.svelte';
	import EmailSettings from '$lib/sales/google/EmailSettings.svelte';
	import LeadSettings from '$lib/sales/lead/LeadSettings.svelte';
	import ReminderSettings from '$lib/sales/settings/ReminderSettings.svelte';
	import WaitingForSettings from '$lib/sales/lead/WaitingForSettings.svelte';
	import StatusSettings from '$lib/sales/people/StatusSettings.svelte';
	import TeamSettings from '$lib/sales/settings/TeamSettings.svelte';
	import WhatsAppSettings from '$lib/sales/whatsapp/WhatsAppSettings.svelte';

	let { data } = $props();
</script>

<svelte:head><title>{data.section.label} · Sales settings</title></svelte:head>

{#key data.section.slug}
	{#if data.section.slug === 'statuses'}
		<StatusSettings />
	{:else if data.section.slug === 'day'}
		<DayPage />
	{:else if data.section.slug === 'team'}
		<TeamSettings />
	{:else if data.section.slug === 'calling'}
		<CallingSettings />
	{:else if data.section.slug === 'whatsapp'}
		<WhatsAppSettings />
	{:else if data.section.slug === 'email'}
		<EmailSettings />
	{:else if data.section.slug === 'reminders'}
		<ReminderSettings />
	{:else if data.section.slug === 'board'}
		<LeadSettings />
	{:else if data.section.slug === 'reasons'}
		<WaitingForSettings />
	{/if}
{/key}
