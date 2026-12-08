<script lang="ts">
	/**
	 * Mark onboarded: the company becomes a portal client and project. Owner: lane H. Laid by the foundation (contract C6) with fixed props; renders nothing
	 * until the lane builds it.
	 */
	// Fixed props (contract C6); the lane uses them.
	let { ...props }: { companyId: string } = $props();
</script>
