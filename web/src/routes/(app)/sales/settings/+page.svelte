<script lang="ts">
	// Owner: lane A (the page). Each section is its lane's component (contract C6), mounted here
	// by the foundation so no lane edits this page for its own section.
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';
	import StatusSettings from '$lib/sales/people/StatusSettings.svelte';
	import DaySettings from '$lib/sales/day/DaySettings.svelte';
	import CallingSettings from '$lib/sales/calls/CallingSettings.svelte';
	import WhatsAppSettings from '$lib/sales/whatsapp/WhatsAppSettings.svelte';
	import EmailSettings from '$lib/sales/google/EmailSettings.svelte';
	import LeadSettings from '$lib/sales/lead/LeadSettings.svelte';
	import FollowUpSettings from '$lib/sales/FollowUpSettings.svelte';

	provideMutator();
</script>

<svelte:head><title>Sales settings · Sales</title></svelte:head>

<PageHeader title="Sales settings" />
<StatusSettings />
<DaySettings />
<FollowUpSettings />
<CallingSettings />
<WhatsAppSettings />
<EmailSettings />
<LeadSettings />
