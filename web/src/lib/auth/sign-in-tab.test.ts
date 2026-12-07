import { describe, expect, it } from "vitest";
import { initialTab, isTeamAddress } from "./sign-in-tab";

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
  it("ignores any other remembered value or error", () => {
    expect(initialTab("client", null)).toBe("client");
    expect(initialTab("nonsense", "google_unavailable")).toBe("client");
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
