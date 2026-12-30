import { redirect } from "@sveltejs/kit";
import { api } from "$lib/api/client";
import type { components } from "$lib/api/schema";
import { safeReturnTo } from "$lib/auth/return-to";
import type { LayoutServerLoad } from "./$types";

/** WhatsApp, Facebook and Instagram open links in their own in-app browser. */
const IN_APP = /WhatsApp|FBAN|FBAV|Instagram/i;

type SignInOptions = components["schemas"]["SignInOptions"];
/** Used when the API does not answer: the page still works, just without the team-address hint,
 *  and asks for an email (codes may go by email only; an email always works). */
const FALLBACK: SignInOptions = { google: true, team_domains: [], whatsapp: false };

export const load: LayoutServerLoad = async ({
  request,
  locals,
  url,
  fetch,
}) => {
  // Someone already signed in has nothing to do here: send them on.
  if (locals.me) redirect(303, safeReturnTo(url.searchParams.get("return_to")));
  let options = FALLBACK;
  try {
    const res = await api(fetch, "/api/auth/sign-in-options", {
      signal: AbortSignal.timeout(2500),
    });
    if (res.ok) options = await res.json();
  } catch {
    // The API is slow or down: keep the fallback.
  }
  return {
    inApp: IN_APP.test(request.headers.get("user-agent") ?? ""),
    options,
  };
};
