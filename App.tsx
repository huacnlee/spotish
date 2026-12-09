// The app's entry: picks the shell for the window (desktop, mini player,
// phone or terminal), and mounts what shows over every shell (Now Playing, About,
// the sign-in prompt, the first-run sheet and the toasts) and the keyboard
// shortcuts, and installs the desktop integration (`src/platform`). Pages
// and state live under `src/`.

import { cleanup, effect, keymap, mount, View } from "nsh";
import { navStackPath, useNsMetry, useScreenTracking } from "nsmetry";
import { layout } from "./src/components/layout";
import { NowPlayingSheet } from "./src/components/player/now-playing";
import { Toaster } from "./src/components/ui/feedback";
import { TitleBar } from "./src/components/ui/title-bar";
import { AboutDialog, FirstRunSheet, ShortcutsDialog, SigningInDialog } from "./src/pages/dialogs";
import { bindRegionKeys, focusRegion } from "./src/components/ui/regions";
import { DesktopShell } from "./src/shells/desktop";
import { MiniShell } from "./src/shells/mini";
import { PhoneShell } from "./src/shells/phone";
import { TerminalShell } from "./src/shells/terminal";
import { back, canBack, canForward, forward, HOME, nav, SEARCH, switchTo } from "./src/nav";
import { installAppMenu } from "./src/platform/app-menu";
import { installDesktopShell } from "./src/platform/desktop";
import { installMediaControls } from "./src/platform/media";
import { followSystemTheme } from "./src/platform/theme";
import { checkForUpdates } from "./src/platform/updater";
import { positionAt } from "./src/backend/types";
import { analytics, routePath } from "./src/state/analytics";
import { isDemo } from "./src/state/engine";
import { announce } from "./src/state/feedback";
import { openLyrics, setAboutOpen, setNowPlayingOpen, setShortcutsOpen } from "./src/state/overlays";
import {
  controlsEnabled,
  cycleRepeat,
  hasTrack,
  next,
  pause,
  play,
  player,
  previous,
  seek,
  toggle,
  toggleLike,
  toggleMute,
  toggleShuffle,
} from "./src/state/player";
import { openExternal } from "./src/state/links";
import { signedIn, signIn } from "./src/state/session";
import { sidebarCollapsed, toggleSidebar } from "./src/state/sidebar";

/** How often a long-running app looks for updates again. */
const UPDATE_EVERY = 6 * 60 * 60 * 1000;

/** Checks for updates; what it finds shows as a toast. `asked`: the user
 * chose Check for Updates…, so "up to date" shows too. */
const checkNow = (asked = false) => void checkForUpdates({ notify: (message, action) => announce(message, action), asked });

/** The desktop integration: the tray and hide-on-close, the application
 * menu, the system's media keys and Now Playing, Omarchy's theme, and
 * updates. Each piece does nothing where its platform has none; everything
 * goes with the root. */
function installPlatform() {
  const shell = installDesktopShell({
    isPlaying: () => player().playing,
    title: () => {
      const p = player();
      return p.title ? (p.artist ? `${p.title} · ${p.artist}` : p.title) : "";
    },
    togglePlay: toggle,
    next,
    previous,
    showNowPlaying: () => setNowPlayingOpen(true),
    mini: () => layout() === "mini",
  });
  installAppMenu(
    () => {
      const p = player();
      return {
        updates: !isDemo,
        signedIn: signedIn() === true,
        sidebar: { shown: layout() === "desktop", collapsed: sidebarCollapsed() },
        controls: controlsEnabled(),
        track: hasTrack(),
        playing: p.playing,
        shuffle: p.shuffle,
        shuffleAvailable: p.shuffleAvailable,
        repeat: p.repeat,
        muted: p.muted,
        liked: p.liked,
        canBack: canBack(),
        canForward: canForward(),
      };
    },
    {
      about: () => setAboutOpen(true),
      checkForUpdates: () => checkNow(true),
      signIn,
      toggleSidebar,
      nowPlaying: () => setNowPlayingOpen(true),
      lyrics: openLyrics,
      home: () => switchTo(HOME),
      search: () => switchTo(SEARCH),
      back,
      forward,
      region: focusRegion,
      toggle,
      next,
      previous,
      toggleShuffle,
      cycleRepeat,
      toggleMute,
      toggleLike,
      shortcuts: () => setShortcutsOpen(true),
      open: openExternal,
    },
  );
  installMediaControls({
    // The position where it is now, so the system's own clock runs on from it.
    player: () => {
      const p = player();
      return { ...p, positionMs: positionAt(p, Date.now()) };
    },
    toggle,
    play,
    pause,
    next,
    previous,
    seek,
    raise: shell.showWindow,
  });
  followSystemTheme();
  // The demo (tests, the web, phones) is no release to update.
  if (!isDemo) {
    checkNow();
    const timer = setInterval(() => checkNow(), UPDATE_EVERY);
    cleanup(() => clearInterval(timer));
  }
}

function Shortcuts() {
  // Media-style keys that leave text editing alone: none of them fires
  // while a text input has the focus. Escape belongs to the overlays.
  // Each is also an item of the application menu (src/platform/app-menu.ts).
  keymap.bind("space", () => toggle(), { when: "notEditing" });
  keymap.bind("mod+shift+right", () => next(), { when: "notEditing" });
  keymap.bind("mod+shift+left", () => previous(), { when: "notEditing" });
  // Ctrl and an arrow move between the window's regions; `?` lists the keys.
  bindRegionKeys();
  keymap.bind("shift+/", () => setShortcutsOpen(true), { when: "notEditing" });
  return <View class="hidden" />;
}

function App() {
  installPlatform();
  // The mini player is Now Playing already: the sheet closes as the window
  // gets small.
  effect(() => {
    if (layout() === "mini") setNowPlayingOpen(false);
  });
  // Anonymous screen views (`/home`, `/album`, never an id), sent in
  // batches and flushed when the app goes to the background or quits.
  useNsMetry(analytics);
  useScreenTracking(analytics, navStackPath(nav, routePath));
  return (
    <View class="flex-1 bg-sidebar">
      <Shortcuts />
      {/* The desktop shell keeps only its columns under the window controls
          clear of them, and the mini player draws a simpler bar of its own;
          the others start below the whole title bar. */}
      <If when={layout() !== "desktop" && layout() !== "mini"}>
        <TitleBar />
      </If>
      <If when={layout() === "desktop"}>
        <DesktopShell />
      </If>
      <If when={layout() === "mini"}>
        <MiniShell />
      </If>
      <If when={layout() === "phone"}>
        <PhoneShell />
      </If>
      <If when={layout() === "terminal"}>
        <TerminalShell />
      </If>
      <NowPlayingSheet />
      <AboutDialog />
      <ShortcutsDialog />
      <SigningInDialog />
      <FirstRunSheet />
      <Toaster bottomOffset={layout() === "desktop" ? 96 : layout() === "mini" ? 16 : 140} />
    </View>
  );
}

mount(App);
