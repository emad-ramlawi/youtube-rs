# youtube-rs

An unofficial, minimal YouTube window for Linux, written in Rust.

> Not affiliated with, endorsed by, or sponsored by Google LLC or YouTube.
> YouTube is a trademark of Google LLC. This app only displays the official
> `youtube.com` website, unmodified, in the system WebKitGTK engine.

A small Rust app that opens `https://www.youtube.com/` in the system
WebKitGTK 6.0 engine on GTK4: native Wayland/X11 windows, no tabs or address bar.

**Features**

- GPU-accelerated rendering and hardware video decoding (VA-API via GStreamer).
- YouTube-only: other sites and downloads are blocked; Google sign-in works in-app.
- Reopens the last page, and the last video **at the second you stopped**, playing.
- Right-click → **Open Link in New Window** opens another app window.
- Title bar with **Back/Forward buttons**, app icon, page title, and your **public IP**
  (as seen on the app's own network route).
- Windows reopen at their **last size**, and on KDE Plasma also their **last position**.
- Separate, persistent profile (stays signed in); no ad blocking or page changes.
- Single-threaded app code on GTK's main loop; no background tasks of its own.

## Get the source

```sh
git clone git@github.com:emad-ramlawi/youtube-rs.git
cd youtube-rs
```

## Build and run

On CachyOS / Arch, the build/runtime dependencies are:

```sh
sudo pacman -S --needed rust pkgconf gtk4 webkitgtk-6.0 gst-plugins-good gst-plugins-bad gst-libav
cargo build --release --locked
./target/release/youtube
```

For Intel GPU video decoding, install `intel-media-driver` if it is missing. GPU
drivers depend on your hardware; the executable uses the system libraries.

## Install to desktop

```sh
cargo build --release --locked
./target/release/youtube --install
```

No sudo is needed. This copies the executable to `~/.local/bin/youtube`, adds
YouTube to your application menu and Desktop folder, and installs the custom
red-and-charcoal video-player SVG icon. The configured XDG Desktop folder and
`$XDG_DATA_HOME` are respected. Run `--install` again after rebuilding to update.
The installed executable runs independently of this source folder; it still
requires the system libraries listed above. Installation preserves login data.
Desktop shortcuts reference a rendered PNG by its full path; the SVG is installed
alongside it. The installer refreshes the desktop application database and KDE's
application cache when their tools are available. If updating an earlier install,
close the app, rerun `--install` from the rebuilt release binary, and reopen from
the application menu. Window and taskbar icons come from the installed icon theme
and application-menu entry, so a build run before `--install` shows a generic icon.
A reboot is not normally needed.

## Uninstall

```sh
rm ~/.local/bin/youtube \
   ~/.local/share/applications/io.github.medosolo.youtube.desktop \
   ~/Desktop/io.github.medosolo.youtube.desktop \
   ~/.local/share/icons/hicolor/256x256/apps/io.github.medosolo.youtube.png \
   ~/.local/share/icons/hicolor/scalable/apps/io.github.medosolo.youtube.svg
rm -r ~/.local/share/youtube ~/.cache/youtube   # also removes login and saved page
```

On KDE, also delete the window rule **"YouTube: remember position"** in
System Settings → Window Management → Window Rules.

## Remember the last page

The app automatically reopens the last YouTube page, including video, playlist
and search URLs. The plain-text URL is saved as
`~/.local/share/youtube/last-url` (or `$XDG_DATA_HOME/youtube/last-url`) as the
page URL changes. Missing or invalid state opens the YouTube home page.
Google login, account redirects and consent URLs do not replace the saved page.
When a window closes (close button, Ctrl+W or Ctrl+Q) on a video, the app asks the
player for its current time and saves the URL with YouTube's start time, like
**Copy video URL at current time** (`…watch?v=ID&t=754s`), so the next launch resumes
there and starts playing, with sound. If the page does not answer within 0.5 s the
window closes anyway with the plain URL. Logging out or killing the app skips this step.

Autoplay also applies to reloads and new windows. YouTube's player sometimes pauses
itself a few seconds after opening; press play if it does (see Troubleshooting).

## Title bar and position

The app draws its own title bar (a GTK header bar, which replaces the desktop's, since
desktop title bars cannot hold app buttons):

```
[←] [→] [icon]     Some video - YouTube        203.0.113.7   [_] [□] [×]
```

- **←** / **→** go back and forward (same as Alt+Left / Alt+Right); each is greyed
  out when there is nowhere to go. They never take keyboard focus, so Space still
  plays/pauses the video.
- The page title sits in the middle and is shortened with "…" when long.
- The public IP is on the right. The taskbar title shows both, e.g.
  `Some video - YouTube — 203.0.113.7`.
- The window buttons follow your desktop's button layout; the bar hides in fullscreen.

After every full page load the page asks `https://api.ipify.org` for the address.
The request goes through WebKit's network process, the same route YouTube traffic
takes, so VPN split-tunnel rules that exclude `WebKitNetworkProcess` are reflected
(a request from the app process itself could take a different route). Only a valid
IP address is ever shown; if the lookup fails, no IP is shown.

Each window's size (title bar included) and maximized state is saved by the app
when it closes, in `~/.local/share/youtube/window-size`; a half-screen snapped window
reopens at its full snapped size. Wayland does not let apps place their own windows, so on KDE
Plasma `--install` adds a KWin rule, **"YouTube: remember position"**, matched to the
app ID, which restores the position. (KWin's own size memory is not used: it does not
remember the size of snapped windows.) Rerunning `--install` updates the rule in place
and keeps your other window rules. Delete `window-size` to reset to 1200 × 800.

## Controls

| Key | Action |
| --- | --- |
| Ctrl+W | Close current window |
| Ctrl+Q | Close all windows and quit (each saves its playback time) |
| Ctrl+R / F5 | Reload |
| Alt+Left / Alt+Right | Back / forward (also the ← / → title-bar buttons) |
| Alt+Home | YouTube home |
| F11 | Toggle window fullscreen |
| YouTube's normal shortcuts | Video controls, including `f`, `k`, arrows |

`./target/release/youtube --help` prints usage without opening a window.

## Acceleration and resource use

The application requests GPU compositing. Hardware video decoding is selected by
WebKit/GStreamer when the GPU, driver, codec and stream permit it; software fallback
is possible. A GPU-rendered window alone does not prove hardware video decoding.

Check available decoders and your driver:

```sh
vainfo
gst-inspect-1.0 va
```

To investigate actual decoder selection, launch with GStreamer diagnostics, play
a video, and inspect the log for an active hardware decoder such as `vah264dec`,
`vavp9dec`, or `vaav1dec`:

```sh
GST_DEBUG='va*:5,decodebin*:4' ./target/release/youtube 2> /tmp/youtube-gstreamer.log
```

YouTube's JavaScript, media and WebKit subprocesses account for most resource use.
The release binary's size excludes shared GTK/WebKit libraries. See
[DEVELOPMENT.md](DEVELOPMENT.md) for decisions and measured verification results.

On the development machine, playback ran with the Intel GPU's video engine active
(VA-API decoding, DMA-BUF output). The stripped executable is about **480 KiB**; while
playing, the WebKit page process used roughly **0.9 GiB PSS**, mostly YouTube itself.
These are single snapshots, not controlled benchmarks.

## Storage and scope

- Data and cookies: `$XDG_DATA_HOME/youtube`, default `~/.local/share/youtube`.
- Last page: `last-url` inside the data directory. Delete it to reopen the home page.
- Window size: `window-size` inside the data directory.
- Disk cache: `$XDG_CACHE_HOME/youtube`, default `~/.cache/youtube`.
- HTTPS documents on `youtube.com` and its subdomains can open, along with
  `accounts.google.com` and `consent.google.com` for sign-in. Media and other
  subresources load from YouTube's usual CDN domains.
- External navigation and downloads are blocked. **Open Link in New Window** (right-click)
  and YouTube links that ask for a new window open another app window, sharing the same
  login and settings. Only allowed YouTube/Google sign-in URLs can open one,
  and script popups without a click are still blocked. The last page navigated in any
  window is the one reopened at the next launch.
- No ad or tracker blocking: the app loads YouTube unmodified (YouTube Premium removes
  ads on the account side).
- Service workers are disabled. YouTube's worker only serves offline/push features and
  otherwise keeps an extra ~100 MiB WebKit process alive.
- Sign in using YouTube's **Sign in** button and complete Google's account flow
  in the same window. Account cookies persist in the app's own profile between
  launches; your regular browser's login is separate.
- This is a Linux application, using GTK4 and the WebKitGTK 6.0 API (2.50 or newer).

Google can reject embedded-browser authentication with a browser-support error;
allowing the login hosts cannot guarantee Google will accept every account or
authentication method. See [Google's embedded-browser guidance](https://developers.google.com/identity/siwg/best-practices).

## WebKit workarounds

The app turns off two WebKit features (`DISABLED_FEATURES` in `src/main.rs`):

- **ThreadedScrolling** — fixes a WebKitGTK 2.54.3/2.54.4 bug: after scrolling with
  the touchpad, the page stopped responding to the mouse (no hover, clicks, search or
  thumbnail loading) while the video kept playing. Scrolling now runs on the page's
  main thread.
- **ServiceWorkers** — avoids an extra ~100 MiB background process (offline/push only).

`cargo test` fails if a WebKit update removes or renames either feature, and the app
then shows a **warning dialog** at startup (and prints a `WARNING` on stderr), so the
workaround cannot silently stop working. Run `cargo test --locked` after WebKit updates.

## Troubleshooting

**The page ignores the mouse but the video keeps playing.** That is the WebKit
rendering-update stall described above. Check:

1. `cargo test --locked` — does `disabled_webkit_features_still_exist` pass?
2. Did the app show "A WebKit workaround is no longer active" at startup? (Running
   `~/.local/bin/youtube` from a terminal also prints a `WARNING` line.)
3. If both are fine, a new WebKit version may stall for another reason. The proven
   diagnosis: while stuck, count `requestAnimationFrame` callbacks for one second
   (0 = stalled) and compare mouse events GTK receives with `mousemove` events the
   page receives. Details, and what was ruled out, are in [DEVELOPMENT.md](DEVELOPMENT.md).

**A video opens muted.** YouTube remembers mute in its own settings. Click the
speaker icon (or press `m`) once; YouTube saves the change and later videos open
with sound. (Unmuting from a script is not saved by YouTube, so the app does not
try.)

**A reopened video pauses after a few seconds.** YouTube's player itself sometimes
calls pause shortly after autoplay; it is not the app or WebKit. Press play; the
app deliberately does not fight YouTube's player.

## Development checks

```sh
cargo fmt --check
cargo test --locked
cargo clippy --all-targets --locked -- -D warnings
```
