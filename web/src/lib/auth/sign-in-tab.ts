/** Which tab of the sign-in page is open, and when a typed address belongs to the team. */

export type SignInTab = "client" | "team";

/** Set to `'team'` when the Google button is pressed, so that browser opens the team tab next time. */
export const SIGN_IN_TAB_KEY = "xp_signin_tab";

/** The team tab when Google just refused the account or this browser used it before; else the client tab. */
export function initialTab(
  remembered: string | null,
  error: string | null,
): SignInTab {
  return error === "not_invited" || remembered === "team" ? "team" : "client";
}

/**
 * True when the text after the last "@" is one of the team's domains. Only the domain counts:
 * no account is looked up, so the answer is the same for an address that exists and one that does not.
 */
export function isTeamAddress(value: string, domains: string[]): boolean {
  const at = value.lastIndexOf("@");
  if (at < 0) return false;
  const domain = value
    .slice(at + 1)
    .trim()
    .toLowerCase();
  return (
    domain !== "" && domains.some((d) => d.trim().toLowerCase() === domain)
  );
}
