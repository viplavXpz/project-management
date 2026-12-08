<script lang="ts">
	/**
	 * The person's WhatsApp tab. Owner: lane D. Laid by the foundation (contract C6) with fixed props; renders nothing
	 * until the lane builds it.
	 */
	// Fixed props (contract C6); the lane uses them.
	let { ...props }: { personId: string } = $props();
</script>
