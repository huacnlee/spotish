// The app's flows on the demo backend (`host.params.backend: "demo"`), with
// the steps a user takes: navigation, playback, the free tier, signing out,
// the phone's drawer and the keyboard.
import { expect, open, test } from "nsh/test";
import { collection } from "../src/backend/fixtures";
import { sortTracks } from "../src/library/track-sort";

/** What a launch after the first one has in its storage. */
const LAUNCHED = { "firstRun:done": "1" };

function desktop(params: Record<string, string | number | boolean> = {}, storage: Record<string, string> = LAUNCHED) {
  return open("../App.tsx", {
    platform: "linux",
    width: 1280,
    height: 800,
    storage,
    host: { params: { backend: "demo", ...params } },
  });
}

function phone(params: Record<string, string | number | boolean> = {}) {
  return open("../App.tsx", {
    platform: "web",
    width: 390,
    height: 844,
    storage: LAUNCHED,
    safeArea: { top: 47, right: 0, bottom: 34, left: 0 },
    host: { params: { backend: "demo", ...params } },
  });
}

test("Back, Forward and the library move through the stack", async () => {
  const app = await desktop();
  await app.waitFor("Good evening, Ada");
  expect(app.enabled("role:button[Go back]")).toBe(false);
  expect(app.enabled("role:button[Go forward]")).toBe(false);

  await app.press("role:button[Morning Static]");
  await app.waitFor("Soft starts for slow mornings.");
  // Opening the same page again does not push it twice.
  await app.press("role:button[Morning Static]");
  await app.press("role:button[Late Trains]");
  await app.waitFor("For the last ride home.");

  await app.press("role:button[Go back]");
  await app.waitFor("Soft starts for slow mornings.");
  await app.press("role:button[Go back]");
  await app.waitFor("Good evening, Ada");
  expect(app.enabled("role:button[Go back]")).toBe(false);

  await app.press("role:button[Go forward]");
  await app.waitFor("Soft starts for slow mornings.");
  await app.press("role:button[Go forward]");
  await app.waitFor("For the last ride home.");
  expect(app.enabled("role:button[Go forward]")).toBe(false);

  // A root (Search) replaces the stack, and clears Forward. On a desktop
  // the header's Search opens a field; the return key opens the page.
  await app.press("role:button[Search]");
  await app.type("label:Search Spotify", "kites");
  await app.submit("label:Search Spotify");
  await app.waitFor("role:button[Kites, The Quiet Fields]");
  expect(app.enabled("role:button[Go back]")).toBe(false);
  expect(app.enabled("role:button[Go forward]")).toBe(false);
});

test("the stack keeps the last few pages, so visiting many doesn't hold them all", async () => {
  const app = await desktop();
  await app.waitFor("Good evening, Ada");
  for (const page of ["Morning Static", "Late Trains", "Harbor Walk", "Liked Songs", "Paper Lanterns", "Neon Orchard"]) {
    await app.press(`role:button[${page}]`);
    await app.wait(100);
  }
  await app.waitFor("Neon Orchard");
  // Past the push's slide, the oldest are let go: four pages over Home.
  await app.wait(800);
  for (const page of ["Paper Lanterns", "Liked Songs", "Harbor Walk"]) {
    await app.press("role:button[Go back]");
    await app.waitFor(`id:page-${page === "Liked Songs" ? "spotify:collection:tracks" : page === "Paper Lanterns" ? "spotify:album:paperlanterns" : "spotify:playlist:harborwalk"}`);
  }
  await app.press("role:button[Go back]");
  await app.waitFor("Good evening, Ada");
  expect(app.enabled("role:button[Go back]")).toBe(false);
});

test("a collection's track plays, and the player bar shows it", async () => {
  const app = await desktop({ premium: true });
  await app.waitFor("Good evening, Ada");
  await app.press("role:button[Paper Lanterns]");
  await app.waitFor("role:button[Slow River, The Quiet Fields]");
  await app.press("role:button[Slow River, The Quiet Fields]");
  await app.waitFor("id:player >> role:button[Pause]");
  expect(app.texts()).toContain("Slow River");
  // Premium plays the chosen track: no free-tier notice.
  expect(app.texts()).not.toContain("Spotify Free shuffles playlists. Premium lets you pick any song.");

  // The position moves on between the player's messages.
  await app.wait(1500);
  expect(app.texts().some((t) => t === "0:01" || t === "0:02")).toBe(true);

  await app.press("id:player >> role:button[Pause]");
  await app.waitFor("id:player >> role:button[Play]");
});

test("a free account hears that it shuffles, once a session", async () => {
  const app = await desktop({ premium: false });
  await app.waitFor("Good evening, Ada");
  await app.press("role:button[Morning Static]");
  await app.waitFor("role:button[First Light, The Quiet Fields]");
  // The demo's free tier starts Morning Static at First Light: pick another
  // song, so what plays is not what was picked, and the notice explains.
  await app.waitFor("role:button[Slow River, The Quiet Fields]");
  await app.press("role:button[Slow River, The Quiet Fields]");
  const notice = "Spotify Free shuffles playlists. Premium lets you pick any song.";
  await app.waitFor(notice);
  // Premium is a crown in the header, named by its label.
  await app.waitFor("role:button[Premium]");
  // It stays visible: playing does not replace it with another message.
  await app.wait(1000);
  expect(app.texts()).toContain(notice);

  await app.waitFor(notice, { state: "gone", timeout: 15000 });
  await app.press("role:button[Neon Orchard]");
  await app.waitFor("role:button[Glass Bees, Mira Vale]");
  await app.press("role:button[Glass Bees, Mira Vale]");
  await app.wait(500);
  expect(app.texts()).not.toContain(notice);
});

test("the user menu links to the project and to sponsoring it", async () => {
  const app = await desktop({ premium: true });
  await app.waitFor("Good evening, Ada");
  await app.press("role:button[User menu: Ada]");
  await app.press("role:menuitem[Sponsor]");
  await app.waitUntil(() => app.openedUrls().length === 1);
  expect(app.openedUrls()).toEqual(["https://github.com/sponsors/huacnlee"]);
});

test("signing out forgets the account's cache and goes back to Home", async () => {
  const app = await desktop({ premium: true });
  await app.waitFor("Good evening, Ada");
  await app.press("role:button[Harbor Walk]");
  await app.waitFor("Salt air and long coats.");
  await app.waitUntil(() => Object.keys(app.storage()).some((k) => k.startsWith("cache:v1:demo-ada:")));

  // Log out asks first; cancelling keeps the account.
  const asked: (string | null | undefined)[] = [];
  app.onDialog((dialog) => {
    asked.push(dialog.title);
    return "Cancel";
  });
  await app.press("role:button[User menu: Ada]");
  await app.press("role:menuitem[Log out]");
  await app.waitUntil(() => asked.length === 1);
  expect(asked).toEqual(["Log out of Spotify?"]);
  await app.wait(300);
  expect(app.shows("role:button[User menu: Ada]")).toBe(true);

  app.onDialog(() => "Log out");
  await app.press("role:button[User menu: Ada]");
  await app.press("role:menuitem[Log out]");
  await app.waitFor("role:button[Log in] >> nth=0");
  await app.waitFor("Good evening, there");
  expect(app.enabled("role:button[Go back]")).toBe(false);
  expect(app.enabled("role:button[Go forward]")).toBe(false);
  await app.waitUntil(() => !Object.keys(app.storage()).some((k) => k.startsWith("cache:v1:demo-ada:")));

  // Another account signs in: it sees its own home, not the last one's.
  await app.press("role:button[Log in] >> nth=0");
  await app.waitFor("Good evening, Sam");
  expect(app.texts()).not.toContain("Good evening, Ada");
});

test("signed out, playing asks to log in", async () => {
  const app = await desktop({ signedIn: false });
  await app.waitFor("role:button[Log in] >> nth=0");
  await app.press("role:button[Neon Orchard, 2023 · Mira Vale]");
  await app.waitFor("role:button[Orchard, Mira Vale]");
  await app.press("role:button[Orchard, Mira Vale]");
  await app.waitFor("Log in to Spotify to play music.");
});

test("signed out, the user menu always offers Log in", async () => {
  const app = await desktop({ signedIn: false });
  await app.press("role:button[User menu: Spotish] >> nth=0");
  await app.waitFor("role:menuitem[Log in]");
  await app.press("role:menuitem[Log in]");
});

test("space plays and pauses, but types in the search field", async () => {
  const app = await desktop({ premium: true });
  await app.waitFor("Good evening, Ada");
  await app.press("role:button[Paper Lanterns]");
  await app.waitFor("role:button[Kites, The Quiet Fields]");
  await app.press("role:button[Kites, The Quiet Fields]");
  await app.waitFor("id:player >> role:button[Pause]");

  await app.press("role:button[Search]");
  await app.type("label:Search Spotify", "glass bees");
  expect(app.value("label:Search Spotify")).toBe("glass bees");
  expect(app.shows("id:player >> role:button[Pause]")).toBe(true);
  await app.submit("label:Search Spotify");
  await app.waitFor("role:button[Glass Bees, Mira Vale]");
  // A press on a song ends the typing: space is the player's again.
  await app.press("role:button[Glass Bees, Mira Vale]");
  await app.waitFor("id:player >> text:Glass Bees");
  await app.waitFor("id:player >> role:button[Pause]");
  await app.keyboard.press("space");
  await app.waitFor("id:player >> role:button[Play]");
});

test("an ad shows its own title and a link to Premium; seeking is off", async () => {
  const app = await desktop({ ad: true });
  await app.waitFor("Fieldnote Coffee");
  expect(app.texts()).toContain("Advertisement");
  expect(app.shows("role:link[Get Premium]")).toBe(true);
  expect(app.enabled("role:button[Next]")).toBe(false);
});

test("the first launch shows the disclaimer once", async () => {
  const app = await desktop({}, {});
  await app.waitFor("Spotish is an unofficial client and is not affiliated with Spotify.");
  expect(app.shows("role:button[Get Spotify Premium]")).toBe(true);
  await app.press("role:button[Start listening]");
  await app.waitFor("Spotish is an unofficial client and is not affiliated with Spotify.", { state: "gone" });
  expect(app.storage()["firstRun:done"]).toBe("1");
});

test("on a phone, the library drawer has the whole sidebar", async () => {
  const app = await phone();
  await app.waitFor("Good evening, Ada");
  await app.press("role:tab[Library]");
  await app.waitFor("role:button[User menu: Ada]");
  expect(app.shows("Late Trains")).toBe(true);

  await app.press("role:button[Late Trains]");
  await app.waitFor("For the last ride home.");
  // The drawer closed, and the page has Back.
  expect(app.shows("role:button[User menu: Ada]")).toBe(false);
  await app.press("role:button[Go back]");
  await app.waitFor("Good evening, Ada");
});

test("the sidebar folds away and comes back", async () => {
  const app = await desktop();
  await app.waitFor("Good evening, Ada");
  expect(app.texts()).toContain("Liked Songs");
  await app.press("role:button[Collapse sidebar]");
  await app.waitFor("role:button[Expand sidebar]");
  expect(app.texts()).not.toContain("Liked Songs");
  // The account comes up to the header, with its menu.
  await app.press("role:button[User menu: Ada]");
  await app.waitFor("role:menuitem[Log out]");
  await app.press("role:button[Expand sidebar]");
  await app.waitFor("Liked Songs");
});

test("opening Spotish again brings its hidden window back", async () => {
  const app = await desktop();
  await app.waitFor("Good evening, Ada");
  const id = app.windowIds()[0];
  const visible = () => app.window(id).state()?.visible;
  expect(visible()).toBe(true);
  // Close hides it (the tray keeps the app); a second launch reopens it.
  await app.press("role:button[Close window]");
  await until(() => visible() === false);
  await app.reopen();
  await until(() => visible() === true);
});

/** Waits up to two seconds for `ok`. */
async function until(ok: () => boolean) {
  for (let i = 0; i < 40 && !ok(); i++) await new Promise((r) => setTimeout(r, 50));
  expect(ok()).toBe(true);
}

test("a small window is the mini player, and a large one the desktop again", async () => {
  const app = await desktop();
  await app.waitFor("Good evening, Ada");
  await app.press("role:button[Paper Lanterns]");
  await app.waitFor("role:button[Slow River, The Quiet Fields]");
  await app.press("role:button[Slow River, The Quiet Fields]");
  await app.waitFor("id:player >> role:button[Pause]");

  // Small: only what plays, with its controls; no sidebar or page.
  await app.setViewport(420, 360);
  await app.waitFor("id:mini-player");
  expect(app.texts()).toContain("Slow River");
  expect(app.texts()).not.toContain("Liked Songs");
  expect(app.texts()).not.toContain("Good evening, Ada");
  await app.press("id:mini-player >> role:button[Pause]");
  await app.waitFor("id:mini-player >> role:button[Play]");
  // Now Playing does not open over it.
  expect(app.count("id:now-playing")).toBe(0);

  // Short but wide is small too.
  await app.setViewport(900, 300);
  await app.waitFor("id:mini-player");

  // Large again: the desktop's shell, the page where it was.
  await app.setViewport(1280, 800);
  await app.waitFor("Liked Songs");
  expect(app.count("id:mini-player")).toBe(0);
  await app.waitFor("id:player >> role:button[Play]");
});

test("the lyrics follow the song, play from a line, and say when there are none", async () => {
  const app = await desktop({ premium: true });
  await app.waitFor("Good evening, Ada");
  await app.press("role:button[Paper Lanterns]");
  await app.waitFor("role:button[Slow River, The Quiet Fields]");
  await app.press("role:button[Slow River, The Quiet Fields]");
  await app.waitFor("id:player >> role:button[Pause]");

  // The bar's Lyrics opens Now Playing on them.
  await app.press("id:player >> role:button[Lyrics]");
  await app.waitFor("id:lyrics >> role:button[Paper boats along the river]");
  expect(app.texts()).toContain("Lyrics provided by Demo");

  // A line pressed plays from it (the demo's lines are 4 s apart), and is
  // the line sung now.
  await app.press("id:lyrics >> role:button[Carry me across the harbor]");
  await app.waitFor("0:28");
  expect(app.shows("id:lyric-now >> text:Carry me across the harbor")).toBe(true);
  // The next starts on time.
  await app.wait(4200);
  expect(app.shows("id:lyric-now >> text:I will never be the same")).toBe(true);

  // Hidden, they stay hidden until shown again.
  await app.press("role:button[Hide lyrics]");
  await app.waitFor("role:button[Show lyrics]");
  expect(app.shows("id:lyrics")).toBe(false);
  await app.press("role:button[Show lyrics]");

  // Low Harbor's songs have none.
  await app.press("role:button[Close Now Playing]");
  await app.press("role:button[Go back]");
  await app.press("role:button[Salt Lines, 2019 · Low Harbor]");
  await app.waitFor("role:button[Breakwater, Low Harbor]");
  await app.press("role:button[Breakwater, Low Harbor]");
  await app.waitFor("id:player >> role:button[Pause]");
  await app.press("id:player >> role:button[Lyrics]");
  await app.waitFor("No lyrics for this song.");
});

test("narrow, a song with no lyrics keeps its cover in their place", async () => {
  // Covers come with the rich demo; the plain one has none to show.
  const app = await desktop({ premium: true, demo: "rich" });
  await app.waitFor("Good evening, Ada");
  await app.press("role:button[Salt Lines, 2019 · Low Harbor]");
  await app.waitFor("role:button[Breakwater, Low Harbor]");
  await app.press("role:button[Breakwater, Low Harbor]");
  await app.waitFor("id:player >> role:button[Pause]");
  await app.press("id:player >> role:button[Lyrics]");
  await app.waitFor("No lyrics for this song.");
  // Wide, the cover is beside the lyrics already: not twice.
  expect(app.shows("id:lyrics-cover")).toBe(false);
  await app.setViewport(600, 900);
  await app.waitFor("id:lyrics-cover");
  expect(app.texts()).toContain("No lyrics for this song.");
});

test("? shows the keyboard shortcuts", async () => {
  const app = await desktop({ premium: true });
  await app.waitFor("Good evening, Ada");
  await app.keyboard.press("shift+/");
  await app.waitFor("id:shortcuts");
  expect(app.texts()).toContain("Keyboard Shortcuts");
  expect(app.texts()).toContain("Go to the sidebar");
});

test("Ctrl and the arrows move between regions; the arrows and Return work inside them", async () => {
  const app = await desktop({ premium: true });
  await app.waitFor("Good evening, Ada");
  // The sidebar: Home, then on down into the library, whose first entry is
  // Liked Songs.
  await app.keyboard.press("ctrl+left");
  await app.keyboard.press("down");
  await app.keyboard.press("enter");
  await app.waitFor("role:header[Liked Songs]");
  // The page: its play button first, then down into its tracks; Return
  // plays the first.
  await app.keyboard.press("ctrl+right");
  await app.keyboard.press("down");
  await app.keyboard.press("enter");
  await app.waitFor("id:player >> role:button[Pause]");
});

test("the music light switches to Current, and Random picks another for each track", async () => {
  const app = await desktop({ premium: true });
  await app.waitFor("Good evening, Ada");
  await app.press("role:button[Paper Lanterns]");
  await app.press("role:button[Slow River, The Quiet Fields]");
  await app.waitFor("id:player >> role:button[Pause]");

  // Current is last on the menu: scrolled to first.
  await app.press("id:player >> role:button[Light: Dots]");
  await app.scroll("role:menuitemradio[01 Dots]", 224);
  await app.press("role:menuitemradio[14 Current]");
  await app.waitFor("id:player >> role:button[Light: Current]");
  expect(app.storage()["visual:effect"]).toBe("current");

  // Opened again, the menu starts at the effect in use: Current is there
  // without a scroll.
  await app.press("id:player >> role:button[Light: Current]");
  await app.press("role:menuitemradio[14 Current]");
  await app.waitFor("id:player >> role:button[Light: Current]");

  // Random picks another effect at once, and says which.
  const shown = () => ["Spectrum", "Ribbons", "Bars", "Aurora", "Wave", "Halo", "Mountains", "Mesh", "Particles", "Strings", "Orb", "Dots", "Grid", "Current"]
    .find((name) => app.shows(`id:player >> role:button[Light: Random (${name})]`));
  await app.press("id:player >> role:button[Light: Current]");
  await app.press("role:menuitemradio[Random]");
  await app.waitUntil(() => shown() !== undefined);
  const first = shown();
  expect(first).not.toBe("Current");
  expect(app.storage()["visual:effect"]).toBe("random");

  // The next track brings another.
  await app.press("id:player >> role:button[Next]");
  await app.waitUntil(() => shown() !== undefined && shown() !== first);
});

test("a playlist's tracks can be sorted by date added, newest first", async () => {
  const uri = "spotify:playlist:morningstatic";
  const tracks = collection(uri)?.tracks ?? [];
  expect(tracks.length).toBeGreaterThan(2);
  const first = tracks[0];
  const newest = sortTracks(tracks, "added")[0];
  // The demo's dates are shuffled against the playlist's order.
  expect(newest.uri).not.toBe(first.uri);

  const app = await desktop();
  await app.waitFor("Good evening, Ada");
  await app.press("role:button[Morning Static]");
  await app.waitFor(`role:button[${first.name}, ${first.artists}]`);
  const before = app.texts();
  expect(before.indexOf(first.name)).toBeLessThan(before.indexOf(newest.name));

  await app.press("role:button[Sort tracks: Custom order]");
  await app.waitFor("role:menuitemcheckbox[Recently added]");
  await app.press("role:menuitemcheckbox[Recently added]");
  await app.waitFor("role:button[Sort tracks: Recently added, descending]");
  const after = app.texts();
  expect(after.indexOf(newest.name)).toBeLessThan(after.indexOf(first.name));
});

test("a playlist can be sorted by title and shown compact", async () => {
  const tracks = collection("spotify:playlist:morningstatic")?.tracks ?? [];
  const alphabetical = sortTracks(tracks, "title");
  expect(alphabetical[0].uri).not.toBe(tracks[0].uri);

  const app = await desktop();
  await app.waitFor("Good evening, Ada");
  await app.press("role:button[Morning Static]");
  await app.waitFor(`role:button[${tracks[0].name}, ${tracks[0].artists}]`);

  await app.press("role:button[Sort tracks: Custom order]");
  await app.press("role:menuitemcheckbox[Title]");
  await app.waitFor("role:button[Sort tracks: Title, ascending]");
  const texts = app.texts();
  expect(texts.indexOf(alphabetical[0].name)).toBeLessThan(texts.indexOf(tracks[0].name));

  // Compact keeps every row, with the sort kept.
  await app.press("role:button[Sort tracks: Title, ascending]");
  await app.press("role:menuitemcheckbox[Compact]");
  await app.waitFor(`role:button[${alphabetical[0].name}, ${alphabetical[0].artists}]`);
  expect(app.shows("role:button[Sort tracks: Title, ascending]")).toBe(true);
});

test("choosing the sort in use again runs it the other way", async () => {
  const tracks = collection("spotify:playlist:morningstatic")?.tracks ?? [];
  const up = sortTracks(tracks, "title");
  const down = sortTracks(tracks, "title", true);
  expect(down[0].uri).not.toBe(up[0].uri);

  const app = await desktop();
  await app.waitFor("Good evening, Ada");
  await app.press("role:button[Morning Static]");
  await app.waitFor(`role:button[${tracks[0].name}, ${tracks[0].artists}]`);

  await app.press("role:button[Sort tracks: Custom order]");
  await app.press("role:menuitemcheckbox[Title]");
  await app.waitFor("role:button[Sort tracks: Title, ascending]");
  const first = app.texts();
  expect(first.indexOf(up[0].name)).toBeLessThan(first.indexOf(down[0].name));

  await app.press("role:button[Sort tracks: Title, ascending]");
  // The entry in use carries its direction.
  await app.press("role:menuitemcheckbox[Title, ascending]");
  await app.waitFor("role:button[Sort tracks: Title, descending]");
  const second = app.texts();
  expect(second.indexOf(down[0].name)).toBeLessThan(second.indexOf(up[0].name));
});

test("library folders open in place and show the folders inside them", async () => {
  const app = await desktop();
  await app.waitFor("Good evening, Ada");
  await app.waitFor("role:button[Road Trips, folder, collapsed]");
  expect(app.shows("role:button[Night Drives, folder, collapsed]")).toBe(false);

  await app.press("role:button[Road Trips, folder, collapsed]");
  await app.waitFor("role:button[Night Drives, folder, collapsed]");
  await app.press("role:button[Night Drives, folder, collapsed]");
  await app.waitFor("role:button[Night Drives, folder, expanded]");
  // A folder stays on the page it was on.
  expect(app.texts()).toContain("Good evening, Ada");

  await app.press("role:button[Road Trips, folder, expanded]");
  await app.waitFor("role:button[Road Trips, folder, collapsed]");
  expect(app.shows("role:button[Night Drives, folder, expanded]")).toBe(false);
});
