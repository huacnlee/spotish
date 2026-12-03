// The application menu, laid out as NSH's design guides ask of a desktop
// app: the app menu, Edit, View, Go, Controls (as Music's), Window and
// Help. Every key App.tsx and `bindRegionKeys` bind is an item here with
// the same keystroke, and both run one function: the keymap's binding,
// which sees the key first, keeps running it; the menu shows it and runs
// it when chosen.
//
// macOS shows it as the menu bar. Windows would show it as the window's bar
// while the title bar shows, and Spotish hides it there (only the shortcuts
// work). Linux keeps the system's title bar (`installDesktopShell`), under
// which GTK would add a bar the app has never had, so it sets none: its
// commands stay on the app's own controls and keys.

import { effect, platform } from "nsh";
import { isAvailable as hasWindow, Menu, type MenuItem } from "nsh/desktop";

/** What the menu shows and runs: the app's state (read tracked, so the
 * menu follows it) and its commands. */
export interface MenuState {
  /** Whether this is a release that updates itself (not the demo). */
  updates: boolean;
  /** Whether an account is signed in (false or unknown: Log In shows). */
  signedIn: boolean;
  /** Whether the sidebar shows (desktop layout) and is folded. */
  sidebar: { shown: boolean; collapsed: boolean };
  /** Whether a track is loaded and the controls can act. */
  controls: boolean;
  /** Whether a track is loaded (Now Playing and the lyrics have one). */
  track: boolean;
  playing: boolean;
  shuffle: boolean;
  shuffleAvailable: boolean;
  repeat: "off" | "context" | "track";
  muted: boolean;
  liked: boolean;
  canBack: boolean;
  canForward: boolean;
}

export interface MenuCommands {
  about(): void;
  checkForUpdates(): void;
  signIn(): void;
  toggleSidebar(): void;
  nowPlaying(): void;
  lyrics(): void;
  home(): void;
  search(): void;
  back(): void;
  forward(): void;
  region(region: "sidebar" | "main" | "header" | "player"): void;
  toggle(): void;
  next(): void;
  previous(): void;
  toggleShuffle(): void;
  cycleRepeat(): void;
  toggleMute(): void;
  toggleLike(): void;
  shortcuts(): void;
  open(url: string): void;
}

export const WEBSITE_URL = "https://huacnlee.github.io/spotish/";
export const ISSUES_URL = "https://github.com/huacnlee/spotish/issues";

/** Keys a text field uses itself: Space, `?`, Option with an arrow (by
 * word) and Ctrl with one (to an end). AppKit tries the menu bar's key equivalents before the
 * field, whatever an item's `when` says (only the GPUI backend reads it),
 * so on macOS such an item shows no shortcut and its keymap binding,
 * which leaves a field's keys alone, runs it. */
const FIELD_KEYS = new Set(["space", "shift+/", "alt+left", "ctrl+left", "ctrl+right", "ctrl+up", "ctrl+down"]);

/** `keystroke` as an item's shortcut on `os`. */
export function shortcutFor(keystroke: string, os: string): string | undefined {
  return os === "macos" && FIELD_KEYS.has(keystroke) ? undefined : keystroke;
}

const REPEAT_LABEL = { off: "Repeat: Off", context: "Repeat: All", track: "Repeat: One" } as const;

/** The application menu for `state` on `os`. */
export function appMenu(state: MenuState, run: MenuCommands, os: string = platform.os): MenuItem[] {
  const sep = { type: "separator" } as const;
  // Keys a field leaves to the app are taken only outside a field.
  const key = (keystroke: string) => ({ shortcut: shortcutFor(keystroke, os), when: "notEditing" as const });
  const off = !state.controls;
  return [
    {
      label: "Spotish",
      submenu: [
        // Spotish's own About: it carries the disclaimer the system's panel has no room for.
        { label: "About Spotish", onSelect: run.about },
        state.updates && { label: "Check for Updates…", onSelect: run.checkForUpdates },
        sep,
        // Always reachable while signed out, whatever the first run chose.
        !state.signedIn && { label: "Log In…", onSelect: run.signIn },
        !state.signedIn && sep,
        { role: "hide", label: "Hide Spotish" },
        { role: "hideOthers" },
        { role: "showAll" },
        sep,
        { role: "quit", label: "Quit Spotish" },
      ],
    },
    {
      label: "Edit",
      submenu: [
        { role: "undo" },
        { role: "redo" },
        sep,
        { role: "cut" },
        { role: "copy" },
        { role: "paste" },
        { role: "selectAll" },
      ],
    },
    {
      label: "View",
      submenu: [
        {
          label: state.sidebar.collapsed ? "Show Sidebar" : "Hide Sidebar",
          disabled: !state.sidebar.shown,
          onSelect: run.toggleSidebar,
        },
        { label: "Now Playing", disabled: !state.track, onSelect: run.nowPlaying },
        { label: "Lyrics", disabled: !state.track, onSelect: run.lyrics },
        sep,
        // No label: AppKit names it Enter or Exit Full Screen as the window is.
        { role: "toggleFullScreen" },
      ],
    },
    {
      label: "Go",
      submenu: [
        { label: "Back", ...key("alt+left"), disabled: !state.canBack, onSelect: run.back },
        { label: "Forward", disabled: !state.canForward, onSelect: run.forward },
        sep,
        { label: "Home", onSelect: run.home },
        { label: "Search", onSelect: run.search },
        sep,
        { label: "Sidebar", ...key("ctrl+left"), disabled: !state.sidebar.shown, onSelect: () => run.region("sidebar") },
        { label: "Page", ...key("ctrl+right"), onSelect: () => run.region("main") },
        { label: "Header", ...key("ctrl+up"), onSelect: () => run.region("header") },
        { label: "Player", ...key("ctrl+down"), onSelect: () => run.region("player") },
      ],
    },
    {
      label: "Controls",
      submenu: [
        { label: state.playing ? "Pause" : "Play", ...key("space"), disabled: off, onSelect: run.toggle },
        { label: "Next Track", ...key("mod+shift+right"), disabled: off, onSelect: run.next },
        { label: "Previous Track", ...key("mod+shift+left"), disabled: off, onSelect: run.previous },
        sep,
        {
          label: "Shuffle",
          checked: state.shuffle,
          disabled: off || !state.shuffleAvailable,
          onSelect: run.toggleShuffle,
        },
        { label: REPEAT_LABEL[state.repeat], disabled: off, onSelect: run.cycleRepeat },
        sep,
        { label: "Mute", checked: state.muted, disabled: off, onSelect: run.toggleMute },
        { label: state.liked ? "Remove from Liked Songs" : "Save to Liked Songs", disabled: off, onSelect: run.toggleLike },
      ],
    },
    {
      label: "Window",
      submenu: [{ role: "minimize" }, { role: "zoom" }, sep, { role: "close" }],
    },
    {
      label: "Help",
      submenu: [
        { label: "Keyboard Shortcuts", ...key("shift+/"), onSelect: run.shortcuts },
        sep,
        { label: "Spotish Website", onSelect: () => run.open(WEBSITE_URL) },
        { label: "Report an Issue…", onSelect: () => run.open(ISSUES_URL) },
      ],
    },
  ];
}

/** Sets the application menu on macOS and Windows, following `state`.
 * Call once from the root component's body; it goes with the root. */
export function installAppMenu(state: () => MenuState, run: MenuCommands): void {
  if (!hasWindow || platform.os === "linux") return;
  effect(() => Menu.setApplicationMenu(appMenu(state(), run)));
}
