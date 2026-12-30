import { describe, expect, it } from "vitest";
import {
  googleError,
  initialTab,
  isTeamAddress,
  looksSendable,
  signInWords,
} from "./sign-in-tab";

describe("initialTab", () => {
  it("opens the client tab by default", () => {
    expect(initialTab(null, null)).toBe("client");
  });
  it("opens the team tab on a browser that remembers it", () => {
    expect(initialTab("team", null)).toBe("team");
  });
  it("opens the team tab when Google refused the account", () => {
    expect(initialTab(null, "not_invited")).toBe("team");
  });
  it("opens the team tab when Google sign-in could not be reached", () => {
    expect(initialTab(null, "google_unavailable")).toBe("team");
    expect(initialTab("client", "google_unavailable")).toBe("team");
  });
  it("ignores any other remembered value", () => {
    expect(initialTab("client", null)).toBe("client");
    expect(initialTab("nonsense", null)).toBe("client");
    expect(initialTab(null, "")).toBe("client");
  });
  it("opens the team tab for an error it has no words for, where the reason is shown", () => {
    expect(initialTab(null, "something_else")).toBe("team");
  });
});

describe("googleError", () => {
  it("says nothing without an error", () => {
    expect(googleError(null)).toBe("");
    expect(googleError("")).toBe("");
  });
  it("explains an account with no access", () => {
    expect(googleError("not_invited")).toBe(
      "That account has no access yet. Ask your contact at the studio to invite you.",
    );
  });
  it("explains that Google sign-in could not be reached", () => {
    expect(googleError("google_unavailable")).toBe(
      "Google sign-in is not working right now. Try again in a minute.",
    );
  });
  it("never leaves an unknown error silent", () => {
    expect(googleError("something_else")).toBe(
      "Sign-in did not work. Try again.",
    );
  });
});

describe("isTeamAddress", () => {
  it("matches the team domain, ignoring case and spaces", () => {
    expect(isTeamAddress("Asha@XPERIE.NZ ", ["xperie.nz"])).toBe(true);
  });
  it("depends only on the domain, never on whether the account exists", () => {
    expect(isTeamAddress("nobody@xperie.nz", ["xperie.nz"])).toBe(true);
    expect(isTeamAddress("asha@xperie.nz", ["xperie.nz"])).toBe(true);
  });
  it("matches any of several domains", () => {
    expect(
      isTeamAddress("a@xplorazzi.com", ["xperie.nz", "xplorazzi.com"]),
    ).toBe(true);
  });
  it("does not match other domains, phone numbers or an empty list", () => {
    expect(isTeamAddress("riya@kestrel.com", ["xperie.nz"])).toBe(false);
    expect(isTeamAddress("riya@notxperie.nz", ["xperie.nz"])).toBe(false);
    expect(isTeamAddress("+91 98765 43210", ["xperie.nz"])).toBe(false);
    expect(isTeamAddress("a@xperie.nz", [])).toBe(false);
  });
  it("uses the text after the last @", () => {
    expect(isTeamAddress("a@b@xperie.nz", ["xperie.nz"])).toBe(true);
  });
});

describe("signInWords and looksSendable", () => {
  it("ask for an email only when codes do not go by WhatsApp", () => {
    const w = signInWords(false);
    expect(w.label).toBe("Email");
    for (const text of [w.label, w.hint, w.placeholder, w.refused, w.another, w.notSendable("98765")]) {
      expect(text.toLowerCase()).not.toContain("whatsapp");
      expect(text).not.toContain("+91");
    }
    expect(looksSendable("riya@kestrel.com", false)).toBe(true);
    expect(looksSendable("+91 98765 43210", false)).toBe(false);
    expect(looksSendable("riya@", false)).toBe(false);
  });
  it("keep the WhatsApp words when codes go by WhatsApp", () => {
    const w = signInWords(true);
    expect(w.label).toBe("Email or WhatsApp number");
    expect(w.notSendable("98765")).toContain("WhatsApp number");
    expect(w.notSendable("riya@")).not.toContain("WhatsApp");
    expect(looksSendable("+91 98765 43210", true)).toBe(true);
    expect(looksSendable("12", true)).toBe(false);
    expect(looksSendable("riya@kestrel.com", true)).toBe(true);
  });
});
