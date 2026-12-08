<script lang="ts">
	/**
	 * Book a meeting with a Meet link on the rep's calendar. Owner: lane E. Laid by the foundation (contract C6) with fixed props; renders nothing
	 * until the lane builds it.
	 */
	// Fixed props (contract C6); the lane uses them.
	let { ...props }: { personId: string; onbooked?: (m: { at: string }) => void } = $props();
</script>
