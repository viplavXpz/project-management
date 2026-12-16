/** Which tab of the sign-in page is open, and when a typed address belongs to the team. */

export type SignInTab = "client" | "team";

/** Set to `'team'` when the Google button is pressed, so that browser opens the team tab next time. */
export const SIGN_IN_TAB_KEY = "xp_signin_tab";

/** The errors the Google sign-in sends the browser back with (`/sign-in?error=…`). */
const GOOGLE_ERRORS: Record<string, string> = {
  not_invited:
    "That account has no access yet. Ask your contact at the studio to invite you.",
  google_unavailable:
    "Google sign-in is not working right now. Try again in a minute.",
};

/** The team tab when Google just sent the person back with an error (only the Google sign-in
 *  writes `?error=`, and the team tab is where its reason is shown), or this browser used it
 *  before; else the client tab. */
export function initialTab(
  remembered: string | null,
  error: string | null,
): SignInTab {
  return googleError(error) !== "" || remembered === "team" ? "team" : "client";
}

/** The sentence for `/sign-in?error=…`: "" without one, and never silent for a code this page
 *  does not know (a new server code must not leave the person with no reason). */
export function googleError(error: string | null): string {
  if (!error) return "";
  return GOOGLE_ERRORS[error] ?? "Sign-in did not work. Try again.";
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

/** The one "no code?" wait time, the same on the sign-in page and the code page (D6). */
export const NO_CODE_WAIT_TEXT = 'No code after 2 minutes? Check your spam folder.';
