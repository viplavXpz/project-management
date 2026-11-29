/** Plain-language sentences for the API's error codes (never show a raw code to a person). */
const MESSAGES: Record<string, string> = {
	last_admin: 'At least one Admin must remain.',
	locked_cap_for_client_role: "Clients can't be given that permission.",
	locked_cap_for_studio_role: 'That permission is only for clients.',
	unknown_capability: "That permission doesn't exist.",
	builtin_role_not_deletable: "Built-in roles can't be deleted. Make a copy to change one.",
	role_in_use: 'This role is still in use. Move people to another role first.',
	side_mismatch: 'That role belongs to the other side (studio or client).',
	role_side_mismatch: 'That role belongs to the other side (studio or client).',
	admin_role_fixed: "The Admin role's permissions can't be changed.",
	builtin_scope_fixed: "A built-in role's project access can't be changed.",
	freelancer_requires_assigned_scope:
		'Freelancers can only have a role that works on assigned projects.',
	role_not_allowed_for_freelancer:
		'Freelancers can only have a role that works on assigned projects.',
	invalid_name: 'Enter a name of up to 80 characters.',
	invalid_display_name: "Enter the person's name.",
	invalid_identifier: 'Enter a valid email address or WhatsApp number.',
	invalid_project_scope: "Client roles don't have a project access setting.",
	name_taken: 'A role with that name already exists.',
	already_invited: 'This person has already been invited.',
	already_exists: 'This person already has an account.',
	workspace_email_required: 'Studio team members need an email address from your company domain.',
	access_end_invalid: 'Choose an access end date that is today or later.',
	never_accepted: "This person hasn't accepted their invitation yet, so they can't be reactivated.",
	unknown_role: "That role doesn't exist.",
	role_exceeds_inviter: "You can't give someone more access than you have.",
	rate_limited: 'Too many requests. Please wait a moment and try again.',
	invalid_request: "Some of what you entered isn't valid. Please check it and try again."
};

const FALLBACK = "That change isn't allowed.";

/** The sentence for a failed API response. */
export async function errorText(res: Response): Promise<string> {
	if (res.status === 401) return 'Your session has ended. Please sign in again.';
	if (res.status === 404) return "That doesn't exist, or you no longer have access to it.";
	try {
		const body = await res.json();
		return MESSAGES[body?.error] ?? FALLBACK;
	} catch {
		return FALLBACK;
	}
}
