// The mini player: a desktop window too small for the sidebar, a page and
// the player bar together shows only what plays. The music light fills the
// window; over it the cover (when there is room), what plays and Like, the
// position and the transport. Wide and short, the cover sits beside the
// rest; otherwise above it. The title bar keeps only the app's mark and
// name, the light menu and a button that makes the window large again (the
// system's minimize and maximize go too: `installDesktopShell`).

import { effect, Text, View, windowSize } from "nsh";
import { Toolbar } from "nsh/base";
import { currentWindow, isAvailable as hasWindow, type WindowRef } from "nsh/desktop";
import { coverColorsQuery } from "../data/queries";
import { LightMenu } from "../components/player/light-menu";
import { LikeButton, NowPlayingSummary, SeekBar, TransportControls } from "../components/player/parts";
import { Cover, IconButton } from "../components/ui/controls";
import { animateLayoutOn } from "../components/ui/motion";
import { Region } from "../components/ui/regions";
import { titleBarArea } from "../components/ui/title-bar";
import { MusicLight } from "../components/ui/toolbar-fx";
import { player } from "../state/player";
import { setCoverTint } from "../state/tint";
import { lightEffect } from "../state/visual";
import { Logo } from "../ui/logo";

/** The size "Expand" gives the window: the desktop's again, with room for
 * the open sidebar. */
const EXPANDED = { width: 1100, height: 760 };

/** The mini top row's height where the app draws no title bar (Linux, full
 * screen). */
const TOP_ROW = 36;

/** The one margin, pt: the content's from the window's sides and bottom
 * and from the title bar, and the mark's from the window's left edge (so
 * it lines up with the cover). */
const PAD = 16;

/** The window being rendered; `currentWindow()` works only while a
 * component renders, so it is found there, not when a button is pressed. */
function renderedWindow(): WindowRef | null {
  if (!hasWindow) return null;
  try {
    return currentWindow();
  } catch {
    return null;
  }
}

export function MiniShell() {
  // Expand makes the window large again: the desktop's shell comes back.
  const win = renderedWindow();
  const expand = () => win?.setBounds({ size: EXPANDED, animated: true });
  // The light and the controls take the cover's colour, as with the bar.
  const colors = coverColorsQuery(() => player().artwork);
  effect(() => setCoverTint(colors()[0] ?? ""));

  const top = () => Math.max(titleBarArea().height, TOP_ROW);
  // Wide and short: the cover beside the words and controls.
  const side = () => windowSize().width >= 1.4 * windowSize().height;
  // The cover takes the room the rest leaves: beside them, the whole height
  // between the margins (so they are even all round), up to 45% of the
  // width; above them, up to 240. With too little room for a 72pt one, it
  // goes.
  const coverSize = () => {
    const { width, height } = windowSize();
    const room = height - top() - 2 * PAD;
    const size = side() ? Math.min(room, width * 0.45) : Math.min(240, width - 2 * PAD, room - 150);
    const fitted = Math.floor(size);
    return fitted < 72 ? 0 : fitted;
  };
  animateLayoutOn(() => `${side()}|${coverSize() > 0}`);

  const details = () => (
    <>
      <View class="flex-row items-center gap-2">
        <NowPlayingSummary cover={0} center={!side()} />
        <LikeButton />
      </View>
      <SeekBar quiet />
      <View class="items-center">
        <TransportControls quiet minimal={windowSize().width < 300} />
      </View>
    </>
  );

  return (
    <View testID="mini-player" class="flex-1">
      <MusicLight effect={lightEffect()} colors={colors()} playing={player().playing} reach={windowSize().height * 0.6} />
      {/* The title bar, simplified: the mark and the name after the
          window controls, then the light menu and Expand. */}
      <View
        testID="mini-title-bar"
        desktop={{ windowDrag: true }}
        class="z-10 shrink-0 flex-row items-center gap-2"
        style={{ height: top(), paddingLeft: titleBarArea().left + PAD, paddingRight: titleBarArea().right + 8 }}
      >
        <Logo size={16} />
        <If when={windowSize().width >= 320}>
          <Text class="text-sm font-semibold text-foreground">Spotish</Text>
        </If>
        <View class="flex-1" />
        <Region.Provider value={{ name: "header" }}>
          <Toolbar accessibilityLabel="Mini player" class="flex-row items-center gap-1">
            <LightMenu placement="bottom" />
            <IconButton name="expand" label="Expand the window" short="Expand" onPress={expand} />
          </Toolbar>
        </Region.Provider>
      </View>
      <Region.Provider value={{ name: "player" }}>
        <If
          when={side()}
          else={
            <View class="z-10 min-h-0 flex-1 items-center justify-center gap-4" style={{ padding: PAD }}>
              <If when={coverSize() > 0}>
                <Cover src={player().artwork} size={coverSize()} class="rounded-xl shadow-xl" />
              </If>
              <View class="w-full max-w-120 gap-1">{details()}</View>
            </View>
          }
        >
          <View class="z-10 min-h-0 flex-1 flex-row items-center gap-5" style={{ padding: PAD }}>
            <If when={coverSize() > 0}>
              <Cover src={player().artwork} size={coverSize()} class="rounded-xl shadow-xl" />
            </If>
            <View class="min-w-0 flex-1 gap-1">{details()}</View>
          </View>
        </If>
      </Region.Provider>
    </View>
  );
}
