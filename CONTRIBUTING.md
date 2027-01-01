# Contributing to Spotish

Contributions are welcome. If you find a bug or have an idea, please open an issue or a pull request.

Please submit **one PR that does one thing** — it is easier to review and faster to merge. Write clean code that
follows the style and organization of the code around it, and make sure the checks below pass.

## Respecting Spotify

Spotish plays through Spotify's own web player with the listener's own account, and it **never blocks, skips, mutes,
hides or shortens Spotify's ads**. Keep it that way: changes that remove ads or get around Spotify Free's limits (on
demand play, skips) will not be merged. Point listeners to Spotify Premium instead. Spotish is unofficial: use
"Spotify" only to say what Spotish works with, and do not use Spotify's logo, green or look.

## Setup

1. **Rust** through [rustup](https://rustup.rs), and on Linux GTK 4.14+ development packages (see NSH's
   [installation guide](https://nsh.dev/docs/installation.md)).
2. **The `nsh` CLI of the NSH release in `ext/spotish-native/Cargo.lock`.** The app follows an NSH release (now `0.12.0`).
   Install that release's build:

   ```sh
   curl -fsSL https://nsh.dev/install.sh | NSH_VERSION=v0.12.0 sh
   nsh --version
   ```

   `nsh --version` prints the release first; it must equal the `version` of `Cargo.lock`'s `nsh-core` entry.

   On Windows: `$env:NSH_VERSION="v0.12.0"; irm https://nsh.dev/install.ps1 | iex`.

3. **A browser with Widevine**: Google Chrome, Chromium, Microsoft Edge or Brave. Only needed to play music, not for
   demo mode or the tests.

### How Spotish depends on NSH

`ext/spotish-native/Cargo.toml` pins NSH's crates (`nsh-core`, and `nsh-engine` and `nsh-testing` for the tests) to one crates.io
release, such as `0.12.0`. CI and release packaging install that release's prebuilt CLI with `native-shell/setup-nsh`
and reject a CLI whose version differs from `nsh-core` in `Cargo.lock`. To move to a newer NSH, change the version of
the three crates in `Cargo.toml`, the `version:` of `setup-nsh` in both workflows and the version in this file and the
README, run in `ext/spotish-native` `cargo update -p nsh-core -p nsh-engine -p nsh-testing`, then run the checks below.

To work against a local NSH checkout instead (for example while changing NSH itself), point the `nsh-*` lines at it
with `path = "../nsh/crates/nsh-core"` (and so on) and use a CLI built from that checkout. Do not commit that change:
nobody else has your checkout.

## Running

`nsh run` builds the engine, bundles the TSX interface and runs it on this machine. `SPOTISH_DEMO=1` selects demo
mode, and `--target tui` runs the terminal interface:

```sh
nsh run
SPOTISH_DEMO=1 nsh run
nsh run --target tui
```

- **Demo mode** (`SPOTISH_DEMO=1`) is the quickest way to work on the interface, and is what Web and mobile run.
- **Importing an existing login.** Set `SPOTISH_PROFILE` to the profile directory of a browser you are already signed
  in to Spotify with (for example `~/.config/chromium` or `~/.config/google-chrome`). Spotish imports that login once
  into its own profile; close that browser first. Without it, press **Log in** and sign in in the window that opens.
- `SPOTISH_BROWSER` picks the browser executable when Spotish does not find yours.

## Checks and tests

Run these before opening a PR; CI runs the same (`.github/workflows/ci.yml`):

- `nsh check`: `cargo check --all-targets`, then `tsc`.
- `nsh build`: describes the crate and bundles the TSX (bundler diagnostics).
- `nsh test`: `cargo test`, then the `*.test.tsx` files headless.
- `cargo test --manifest-path ext/spotish-native/Cargo.toml`: the Rust crate alone.
- `node --check src/bridge/bridge.js`: checks that the bridge parses.
- `node --test tests/bridge/*.test.mjs`: the bridge's tests.

```sh
nsh check
nsh build
nsh test
cargo test --manifest-path ext/spotish-native/Cargo.toml
node --check src/bridge/bridge.js
node --test tests/bridge/*.test.mjs
```

Tests never need a Spotify account or the network: test the engine on recorded bridge payloads
(`ext/spotish-native/src/spotify/fixtures/`), and the interface against demo data. If a test runs something that makes temporary
directories, point `TMPDIR` outside the repository.

## Commits and pull requests

Spotish follows [NSH's rules](https://github.com/longbridge/nsh/blob/main/CONTRIBUTING.md) for commits and pull
requests:

- **Every change goes through a pull request; nothing is pushed to `main` directly.** That includes documentation,
  version bumps and CI or workflow fixes. Make a topic branch, push it, open a PR against `main`, and merge it once
  CI passes.
- **One commit, one PR: one thing.** No unrelated refactors, cleanups or formatting along the way. A change that does
  two things is two PRs.
- **Subjects and PR titles are `<area>: <What the change does>`.** The area is lower case and names one part, never
  several separated by commas. For a change that spans parts, name the part it is mostly about. After the colon comes
  an imperative sentence that starts with a capital letter, with no trailing period, about 72 characters in all. Say
  what it does for people using Spotish, not which files changed. Never use conventional prefixes (`fix:`, `feat:`).

  The areas:

  | Area | What it covers |
  | --- | --- |
  | `engine` | The Rust engine: the browser, CDP and the session (`ext/spotish-native/src/spotify/`, `ext/spotish-native/src/exports.rs`) |
  | `bridge` | The script that drives the web player (`src/bridge/`) |
  | `audio` | The audio meter (`ext/spotish-native/src/audio.rs`, `src/platform/audio.ts`) |
  | `media` | The system's media controls and keys (`ext/spotish-native/src/media.rs`, `src/platform/media.ts`) |
  | `theme` | The system theme and the color tokens (`ext/spotish-native/src/theme.rs`, `theme.json`) |
  | A screen or component | A part of the interface, in snake case: `player`, `now_playing`, `lyrics`, `sidebar`, `header`, `home`, `search`, `collection`, `nav`, `ui` (the shared controls) |
  | `desktop`, `phone`, `tui` | One shell (`src/workspace/`) |
  | `data` | Queries and the cache (`src/data/`) |
  | `ci`, `release` | The workflows: checks, and packaging and publishing |
  | `website`, `docs`, `tests` | The site, the documentation, the tests alone |

  For example: `lyrics: Show the lyrics in Now Playing`, `nav: Keep the last four pages in the stack`,
  `ci: Install GStreamer for the Linux builds`.
- **The body explains why**, wrapped at 72 columns. A change made for speed or memory includes its before and after
  numbers (`nsh test --trace`, or `tests/bench.test.tsx`).
- **A PR follows the template** (`.github/pull_request_template.md`): what it changes and why, screenshots of anything
  visible, and how it was tested, including what was not.
- End AI-assisted commits with a `Co-Authored-By:` line naming the model.

## Project layout

The folders follow [Nex](https://github.com/huacnlee/nex), as in the other NSH apps:

```text
App.tsx                 the app root: picks the shell, mounts the overlays, shortcuts
theme.json              the color tokens, light and dark. Draw with tokens, never raw colors
src/ui/                 the design system: tokens, icons, controls, menus, motion. Wrap each `nsh/base` component once here
src/workspace/          the shells (desktop, mini, phone, terminal) and what they are made of: sidebar, header, page
src/pages/              Home, Search and collections
src/library/            cards, track lists and their sorting
src/player/             the player bar, Now Playing, lyrics, shared pieces (transport, seek bar, like)
src/overlays/           what opens over every page: About, shortcuts, the sign-in prompt, the first-run sheet
src/state/              the stores (engine, player, session, feedback), the one owner of what the backend reports; navigation
src/backend/            the `Backend` interface and its implementations: the engine (desktop, TUI), demo data (Web, mobile, tests)
src/data/               data loading and the cache (keyed by account, cleared on sign-out)
src/platform/           platform integrations: tray, app menu, media keys, system theme, updater
src/bridge/             bridge.js, the script installed in the web player, and the TSX copy generated from it
ext/spotish-native/     the Rust engine
assets/icon/            the app icon
tests/                  the app's flows on the demo backend, unit tests, the bridge's tests, opt-in benchmarks
docs/DESIGN.md          the design
website/                the website, and the installers it serves
```

In the engine (`ext/spotish-native/src/`):

- `spotify/` runs and drives Spotify's web player in your browser over the DevTools protocol (browser discovery and
  launch, the CDP connection, the session), the typed models of what it returns, and demo data.
- `exports.rs` is what the engine exports to TSX (`#[class]` classes and `JsObject` types). This is the only door
  between Rust and TSX; keep it typed.

`src/bridge/bridge.js` reads what the player uses to talk to Spotify and reports the player's state. Every selector and
query name of the web player is read in this one file, so a change to Spotify's web player is mended here. The engine
embeds it; after editing it, run `node src/bridge/gen-source.mjs`.

The website (`website/`, Astro) is separate: `cd website && bun install && bun run build`. It also serves the
installers, `website/public/install.sh` and `install.ps1`.

`installer/` makes the installer for Windows, `spotish-windows-x86_64-setup.exe`, with the latest
[NSH Setup](https://github.com/huacnlee/nsh-setup): `setup.iss` is its script, and `theme.json` and the icons its look.
The workflow installs and removes it on Windows before it is published. It needs no administrator, and installs where
`install.ps1` does, so either one updates the other.

## Built on NSH

Read NSH's [coding and design guides](https://nsh.dev/docs) before changing the interface, and keep the look Spotish's
own.
