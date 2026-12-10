<script lang="ts">
	/** One section of Sales settings; each is its lane's component (contract C6). */
	import CallingSettings from '$lib/sales/calls/CallingSettings.svelte';
	import DaySettings from '$lib/sales/day/DaySettings.svelte';
	import FollowUpSettings from '$lib/sales/FollowUpSettings.svelte';
	import EmailSettings from '$lib/sales/google/EmailSettings.svelte';
	import LeadSettings from '$lib/sales/lead/LeadSettings.svelte';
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
		<DaySettings />
		<FollowUpSettings />
	{:else if data.section.slug === 'team'}
		<TeamSettings />
	{:else if data.section.slug === 'calling'}
		<CallingSettings />
	{:else if data.section.slug === 'whatsapp'}
		<WhatsAppSettings />
	{:else if data.section.slug === 'email'}
		<EmailSettings />
	{:else if data.section.slug === 'board'}
		<LeadSettings part="board" />
	{:else if data.section.slug === 'reasons'}
		<LeadSettings part="reasons" />
	{/if}
{/key}
