<script lang="ts">
	// Owner: lane A (the page). Each section is its lane's component (contract C6), mounted here
	// by the foundation so no lane edits this page for its own section.
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import StatusSettings from '$lib/sales/people/StatusSettings.svelte';
	import DaySettings from '$lib/sales/day/DaySettings.svelte';
	import CallingSettings from '$lib/sales/calls/CallingSettings.svelte';
	import WhatsAppSettings from '$lib/sales/whatsapp/WhatsAppSettings.svelte';
	import EmailSettings from '$lib/sales/google/EmailSettings.svelte';
	import LeadSettings from '$lib/sales/lead/LeadSettings.svelte';
</script>

<svelte:head><title>Sales settings · Sales</title></svelte:head>

<PageHeader title="Sales settings" />
<EmptyState line="Coming soon." testid="sales-coming-soon" />
<StatusSettings />
<DaySettings />
<CallingSettings />
<WhatsAppSettings />
<EmailSettings />
<LeadSettings />
