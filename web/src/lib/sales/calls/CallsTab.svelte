<script lang="ts">
	/**
	 * The person's Calls tab. Owner: lane C. Laid by the foundation (contract C6) with fixed props; renders nothing
	 * until the lane builds it.
	 */
	// Fixed props (contract C6); the lane uses them.
	let { ...props }: { personId: string } = $props();
</script>
