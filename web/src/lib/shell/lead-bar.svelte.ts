/**
 * The lead page's own action bar on a phone (16 Dec 2026, owner's decision): while a lead is
 * open, its Call · Log outcome · … bar takes the place of the app's bottom menu (one bar, not
 * two). The lead page sets `open` while it shows; the app layout leaves the bottom bar out then.
 * Back and the top strip still navigate.
 */
export const leadBar = $state({ open: false });
