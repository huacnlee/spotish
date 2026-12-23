// The application menu: its layout, the keys it shares with the keymap and
// the state it follows. Pure: built from a given state, no window needed.
import { describe, expect, test } from "nsh/test";
import type { MenuItem } from "nsh/desktop";

import { appMenu, ISSUES_URL, type MenuCommands, type MenuState, shortcutFor } from "../src/platform/app-menu";

type Item = Exclude<MenuItem, { type: "separator" }>;
type Entry = MenuItem | null | undefined | false;

const items = (m: readonly Entry[]) => m.filter((i): i is MenuItem => !!i);
const titles = (m: readonly Entry[]) => items(m).map((i) => (i as Item).label);
const menu = (m: readonly Entry[], label: string) => items((items(m).find((i) => (i as Item).label === label) as Item).submenu ?? []);
const item = (m: readonly Entry[], label: string) => items(m).find((i) => (i as Item).label === label) as Item;

const STATE: MenuState = {
  updates: true,
  signedIn: true,
  sidebar: { shown: true, collapsed: false },
  controls: true,
  track: true,
  playing: false,
  shuffle: true,
  shuffleAvailable: true,
  repeat: "off",
  muted: false,
  liked: false,
  canBack: true,
  canForward: false,
};

function commands(calls: string[]): MenuCommands {
  const c = (name: string) => () => void calls.push(name);
  return {
    about: c("about"), checkForUpdates: c("updates"), signIn: c("signIn"), toggleSidebar: c("sidebar"), nowPlaying: c("nowPlaying"),
    lyrics: c("lyrics"), home: c("home"), search: c("search"), back: c("back"), forward: c("forward"),
    region: (r) => void calls.push(`region:${r}`), toggle: c("toggle"), next: c("next"), previous: c("previous"),
    toggleShuffle: c("shuffle"), cycleRepeat: c("repeat"), toggleMute: c("mute"), toggleLike: c("like"),
    shortcuts: c("shortcuts"), open: (url) => void calls.push(`open:${url}`),
  };
}

describe("application menu", () => {
  test("the standard menus, in order, with the platform's roles", () => {
    const m = appMenu(STATE, commands([]), "macos");
    expect(titles(m)).toEqual(["Spotish", "Edit", "View", "Go", "Controls", "Window", "Help"]);
    const roles = (label: string) => menu(m, label).map((i) => ("type" in i ? "---" : (i.role ?? i.label)));
    expect(roles("Spotish")).toEqual(["About Spotish", "Check for Updates…", "---", "hide", "hideOthers", "showAll", "---", "quit"]);
    expect(roles("Edit")).toEqual(["undo", "redo", "---", "cut", "copy", "paste", "selectAll"]);
    expect(roles("Window")).toEqual(["minimize", "zoom", "---", "close"]);
    expect(roles("View").at(-1)).toBe("toggleFullScreen");
  });

  test("signed out, the app menu offers Log In", () => {
    const calls: string[] = [];
    const out = menu(appMenu({ ...STATE, signedIn: false }, commands(calls), "macos"), "Spotish");
    const login = out.find((i) => !("type" in i) && i.label === "Log In…") as Item;
    expect(login).toBeDefined();
    login.onSelect?.();
    expect(calls).toEqual(["signIn"]);
  });

  test("every key the app binds is an item with that keystroke, off the text fields", () => {
    const m = appMenu(STATE, commands([]), "windows");
    const keys = (label: string) => menu(m, label).flatMap((i) => ("type" in i || !i.shortcut ? [] : [[i.shortcut, i.when]]));
    expect(keys("Controls")).toEqual([["space", "notEditing"], ["mod+shift+right", "notEditing"], ["mod+shift+left", "notEditing"]]);
    expect(keys("Go")).toEqual([
      ["alt+left", "notEditing"],
      ["ctrl+left", "notEditing"],
      ["ctrl+right", "notEditing"],
      ["ctrl+up", "notEditing"],
      ["ctrl+down", "notEditing"],
    ]);
    expect(keys("Help")).toEqual([["shift+/", "notEditing"]]);
  });

  test("on macOS, keys a text field types or moves with are left to the keymap", () => {
    for (const k of ["space", "shift+/", "alt+left", "ctrl+left", "ctrl+down"]) expect(shortcutFor(k, "macos")).toBeUndefined();
    expect(shortcutFor("mod+shift+right", "macos")).toBe("mod+shift+right");
    expect(shortcutFor("space", "windows")).toBe("space");
    const m = appMenu(STATE, commands([]), "macos");
    expect(item(menu(m, "Controls"), "Play").shortcut).toBeUndefined();
    expect(item(menu(m, "Controls"), "Next Track").shortcut).toBe("mod+shift+right");
  });

  test("items run the app's commands", () => {
    const calls: string[] = [];
    const m = appMenu(STATE, commands(calls), "macos");
    item(menu(m, "Spotish"), "About Spotish").onSelect!();
    item(menu(m, "Spotish"), "Check for Updates…").onSelect!();
    item(menu(m, "View"), "Hide Sidebar").onSelect!();
    item(menu(m, "Go"), "Search").onSelect!();
    item(menu(m, "Go"), "Player").onSelect!();
    item(menu(m, "Controls"), "Play").onSelect!();
    item(menu(m, "Help"), "Report an Issue…").onSelect!();
    expect(calls).toEqual(["about", "updates", "sidebar", "search", "region:player", "toggle", `open:${ISSUES_URL}`]);
  });

  test("labels, checks and enabled states follow the state", () => {
    const playing = appMenu({ ...STATE, playing: true, liked: true, repeat: "track", sidebar: { shown: true, collapsed: true } }, commands([]), "macos");
    expect(item(menu(playing, "Controls"), "Pause")).toBeDefined();
    expect(item(menu(playing, "Controls"), "Repeat: One")).toBeDefined();
    expect(item(menu(playing, "Controls"), "Remove from Liked Songs")).toBeDefined();
    expect(item(menu(playing, "Controls"), "Shuffle").checked).toBe(true);
    expect(item(menu(playing, "View"), "Show Sidebar")).toBeDefined();

    const idle = appMenu({ ...STATE, controls: false, track: false, updates: false, canBack: false, sidebar: { shown: false, collapsed: false } }, commands([]), "macos");
    // What cannot act is disabled, not hidden.
    expect(menu(idle, "Controls").every((i) => "type" in i || i.disabled)).toBe(true);
    expect(item(menu(idle, "View"), "Now Playing").disabled).toBe(true);
    expect(item(menu(idle, "View"), "Hide Sidebar").disabled).toBe(true);
    expect(item(menu(idle, "Go"), "Back").disabled).toBe(true);
    expect(item(menu(idle, "Go"), "Home").disabled).toBeFalsy();
    // The demo is no release to update.
    expect(item(menu(idle, "Spotish"), "Check for Updates…")).toBeUndefined();
  });
});
