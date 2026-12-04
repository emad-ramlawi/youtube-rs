# Development log

## Current state (read this first) — 2026-12-04

The log below is chronological; later entries override earlier ones. Today the app is:

- Rust + GTK4 + WebKitGTK 6.0 (`webkit6` crate), single-threaded app code on GTK's
  main loop. Default GTK renderer (Vulkan). No ad blocking, no CPU-priority tweak, no
  renderer/video-sink/env-var workarounds.
- Features: YouTube-only navigation (+ Google sign-in hosts), downloads blocked,
  persistent profile, Open Link in New Window, last page + playback time resume
  (saved on window close), public IP in the window title (fetched via the page's
  network route), window size saved by the app (`window-size`) and position by a
  KWin rule installed by `--install`.
- WebKit features disabled (`DISABLED_FEATURES`): `ServiceWorkers`,
  `ThreadedScrolling` (fix for the scroll-triggered input freeze, see the last
  entry). `cargo test` verifies both still exist in the installed WebKit.

## Goal — 2026-11-03

Build a very small Rust application that opens YouTube, launches from a terminal,
and uses GPU acceleration. Priorities: low wrapper overhead, responsive startup,
and minimal UI. Keep the work documented in Markdown as requested.

## Environment inspected

- Workspace: `/home/medo/Solo/youtube`; initially empty.
- CachyOS (Arch Linux family), Wayland session.
- Rust 1.99.1 and Cargo 1.99.1.
- Installed GTK 3.24.52 and WebKitGTK 4.1 API version 2.54.2.
- GPU: Intel Raptor Lake-P Iris Xe (`8086:a7a0`).
- GStreamer 1.28.8 `va` plugin exposes H.264, VP8, VP9 and AV1 hardware decoders.
- `vainfo` successfully initializes the Intel iHD VA-API driver on Wayland.
- GTK4/WebKitGTK 6.0 were not available together through pkg-config.
- No existing source code or applicable `AGENTS.md` files found.

## Architecture and decisions

- (Superseded by the GTK4/WebKit 6 follow-up below.) Rust directly uses GTK3 and the installed WebKitGTK engine. No frontend bundle,
  JavaScript framework, local server, IPC bridge, or bundled browser engine.
- The GTK3 API matches the installed WebKitGTK 4.1 library. The GTK3 Rust binding
  is unmaintained; a future GTK4/WebKit6 migration is an option once installed.
- One native window and one webview, with the normal GTK event loop (no polling).
  `GtkApplication` reuses the existing window when launched again over D-Bus.
- GPU compositing policy is `Always`. Video decoding remains GStreamer's job;
  available hardware decoders have rank 257 locally, so no forced codec ranks or
  global environment changes are needed. Availability alone does not prove that
  an actual YouTube stream uses a hardware decoder.
- Preserve a disk cache and cookies in app-specific XDG directories. Disable the
  back/forward page cache to avoid retaining entire inactive documents.
- Restrict document navigation to HTTPS `youtube.com` and its subdomains on port
  443. Parse URLs with GLib, including host boundaries, credentials and port checks.
  CDN subresources remain unrestricted so media and images can load normally.
- No extra windows, external browser launches, or downloads. User-initiated
  YouTube links requesting another window are handled in the current view.
- The initial strict implementation blocked Google account pages. The follow-up
  sign-in change below permits the exact account and consent hosts.
- Retain WebKit's security defaults and explicitly enable its process sandbox.
- Release profile: speed optimization, thin LTO, one codegen unit, stripped
  symbols, abort on panic. Runtime browser costs dominate wrapper code size.

## Sources checked

- [WebKitGTK 2.54 release highlights](https://www.webkitgtk.org/2026/09/16/webkitgtk-2.54-highlights.html):
  current compositor and multimedia behavior.
- [WebKitGTK acceleration policy](https://www.webkitgtk.org/reference/webkit2gtk/stable/method.Settings.set_hardware_acceleration_policy.html).
- [WebKit2GTK Rust bindings](https://docs.rs/webkit2gtk/2.0.2/webkit2gtk/), also
  inspected downloaded binding sources for exact API signatures.
- [Wry platform considerations](https://docs.rs/wry/latest/wry/): considered;
  direct GTK/WebKit avoids another abstraction for this Linux-only application.

## Implementation

- Added Cargo manifest, release profile and target ignore rule.
- Added native application, persistent profile, navigation policy, fullscreen,
  keyboard shortcuts, load/process error logging, and small CLI help/version.
- Added navigation policy tests because domain restrictions must reject deceptive
  hosts, URL credentials, alternate schemes and nonstandard ports.
- Initial dependency fetch ran before a Rust target existed and Cargo rejected
  the incomplete manifest; adding `src/main.rs` resolves that setup ordering issue.
- First compilation exposed a bindings API difference: `webkit2gtk` exports its
  extension traits directly rather than through `prelude`. Corrected the imports.
- Runtime launch exposed a deprecated no-op hyperlink-auditing setter in current
  WebKit. Removed that setting to avoid a warning on every launch.
- Simplified argument handling after review: the application accepts help/version
  or no arguments, with unknown arguments returning a nonzero status.

## Verification

| Check | Result |
| --- | --- |
| `cargo build --release --locked` | Passed, including final rebuild after warning cleanup |
| `cargo fmt --check` | Passed |
| `cargo test --locked` | Passed: 2 tests; 5 accepted and 15 rejected navigation cases |
| `cargo clippy --all-targets --locked -- -D warnings` | Passed |
| Graphical launch | Opened on the existing KDE Wayland session |
| Live document | AT-SPI accessibility tree reports a YouTube web document, search field, navigation links and home content |
| `--help`, `--version` | Correct output, no new window |
| Unknown option | Exit status 1 with an explanatory message |
| Persistent storage | Cookie database, local storage, service worker registration and cache files created in the intended XDG directories |
| Release artifact | Final build: 386,344 bytes (about 377 KiB), excluding system libraries |
| Second launch | Exit status 0; activated the existing app in about 24 ms in one run (not a cold-start benchmark) |
| YouTube video playback | Verified in the temporary playback probe described below |
| Active hardware decoding | `vavp9dec0` negotiated DMA-BUF output on the Intel GPU while playback advanced |

### Resource measurement caveat

One unscientific snapshot of the loaded YouTube home page, with GStreamer debug
logging enabled, showed approximately 757 MiB of aggregate proportional set size
(PSS) for the Rust/GTK process plus the WebKit network and web processes. Process
PSS values were 77,739 / 63,752 / 633,980 KiB. This is not a controlled benchmark:
the page, runtime state, graphics driver and shared mappings affect memory use.
It demonstrates why a small executable cannot promise a tiny YouTube memory
footprint. No baseline-browser comparison or startup benchmark has been performed.

### Playback verification

An accessibility-based attempt to fill YouTube's search field could read the field,
but the current WebKit accessibility interface did not expose editable text. The
AT-SPI synthetic keyboard call reported success without inserting text either.

To verify the player without adding automation interfaces to the shipped app,
created a temporary source copy at `target/playback-smoke.rs` and compiled it
directly with `rustc`, reusing the release dependency artifacts. Differences from
the normal source:

1. Open the public Blender film at
   `https://www.youtube.com/watch?v=aqz-KE-bpKQ` instead of the home page.
2. Use a separate application ID and temporary data/cache directories.
3. Allow autoplay in this probe so playback can start without keyboard automation.
4. Every five seconds, evaluate read-only JavaScript to report the video element's
   time, paused state, readiness, dimensions and error, alongside the page title.

The normal source retains its original home URL, requires a playback gesture and
contains no polling timer or diagnostic JavaScript. The probe used the same
installed WebKit engine, GPU settings, sandbox and navigation policy.

```sh
XDG_DATA_HOME="$PWD/target/probe-data" \
XDG_CACHE_HOME="$PWD/target/probe-cache" \
GST_DEBUG_NO_COLOR=1 GST_DEBUG='va*:5,decodebin*:4' \
./target/playback-smoke 2> target/playback-smoke.log
```

Observed results:

- Page title: `Big Buck Bunny 60fps 4K - Official Blender Foundation Short Film - YouTube`.
- The actual automatically selected stream was **854 × 480 at 30 fps**. The title
  mentioning 4K is not evidence of 4K playback; no 4K test was performed.
- Video time advanced through 1.68, 6.69, 11.67 and 16.69 seconds with
  `paused: false` and `readyState: 4`, and no video-element error.
- GStreamer log reports `vavp9dec0` negotiating
  `video/x-raw(memory:DMABuf)` with NV12 output at 854 × 480, confirming actual
  VA-API VP9 decoding rather than merely discovering available decoders.
- GStreamer emitted a driver buffer-size warning during allocation; playback
  continued. No application-level workaround was required.
- The temporary test source, binary, profiles and logs are under ignored `target/`.

### Final state and remaining limits

- Normal app rebuilt after removing the obsolete WebKit setter; format and strict
  Clippy checks pass after that change.
- Test instances are closed and the normal release application is reopened on
  YouTube's home page, without diagnostic logging or test instrumentation.
- No system packages were installed and no driver/global environment settings
  were modified. Only project files and application/test profiles were created.
- Fullscreen/keyboard handlers are implemented, but exhaustive interactive
  shortcut testing has not been performed.
- The initial strict domain scope blocked Google sign-in; the follow-up below
  changes that policy. CPU use, cold-start timing, 4K performance and comparisons
  against other browsers remain unbenchmarked.

## Follow-up: enable Google sign-in — 2026-11-03

The user requested the ability to sign in to YouTube. Extended the navigation
allowlist to exact HTTPS hosts `accounts.google.com` and `consent.google.com`,
while retaining YouTube domains and the existing port/credential checks. Other
Google services and lookalike account domains stay blocked. Both ordinary and
user-initiated new-window navigation use the same policy, keeping login in the
existing window. The existing persistent cookie database also stores account
cookies; no credentials are collected by the Rust application.

Added regression cases for account login, challenge and cookie-check URLs,
consent, mixed-case hosts, deceptive Google subdomains, URL credentials,
nonstandard ports and HTTP. Updated usage documentation to describe login and
the separate app profile.

Reviewed [Google's sign-in best practices](https://developers.google.com/identity/siwg/best-practices):
Google can reject embedded authentication. This is a possible provider-side
restriction, distinct from the navigation block fixed here. No user-agent spoofing,
cookie importing, TLS exceptions or sandbox changes are introduced.

Validation completed:

- `cargo fmt` completed successfully.
- `cargo test --locked`: all 3 tests passed, including the new Google sign-in
  allowlist cases and rejection of unrelated/deceptive domains.
- `cargo clippy --all-targets --locked -- -D warnings`: passed.
- `cargo build --release --locked`: passed. Updated executable: 386,504 bytes
  (about 377 KiB, excluding system libraries).
- Restarted the normal application with the updated release binary. Its live
  accessibility tree showed Google's login form with the email-recovery and Next
  controls inside the YouTube window. No credentials or verification codes were
  requested, read or entered during development.
- WebKit subsequently reported `WebProcessTerminationReason::Crashed`, and the
  journal recorded a WebKit process abort. The user reported closing the app
  during this check. The cause was not established; closing the window is not
  proof of the cause of a WebKit abort.
- The user will test the complete account flow. Development did not reopen the
  application after that instruction. Successful account authentication and
  signed-in session persistence remain unverified until that manual test.

Ready for the user's test:

```sh
./target/release/youtube
```

Click **Sign in**, complete the Google flow, and relaunch after signing in to
check persistence. Report any browser-support error or page crash if it occurs.

## Follow-up: last page and desktop installation — 2026-11-03

- Added last-page persistence through WebKit URI notifications, including
  navigation within YouTube without a full page reload.
- The last URL is a private plain-text file at `$XDG_DATA_HOME/youtube/last-url`,
  default `~/.local/share/youtube/last-url`. Startup validates the URL and falls
  back to the YouTube home page if the file is missing or invalid.
- Only regular YouTube hosts are remembered. Google sign-in, consent, account
  redirects and YouTube sign-in/logout/redirect endpoints do not overwrite state.
- Google session cookies remain in the existing `cookies.sqlite` and WebKit
  site storage. No password manager or password-storage feature was added.
- Added `--install`: copies the running executable to `~/.local/bin/youtube`,
  creates an application-menu entry and executable shortcut in the user's Desktop
  directory, and writes an SVG to the user hicolor icon theme. Uses XDG data and
  Desktop paths, with `~/Desktop` as fallback. No sudo or external commands.
- Installation stages and renames the executable so an existing install can be
  updated even when running. Existing profile/login data is preserved.
- Created a red-gradient video-player icon with a white play triangle, progress
  slider and dark rounded frame at `assets/io.github.medosolo.youtube.svg`.
- Desktop entry uses an absolute executable path and desktop-entry escaping.
  Reference: [freedesktop Exec specification](https://specifications.freedesktop.org/desktop-entry/latest/exec-variables.html).
- One initial patch was rejected because it listed the same file twice; that
  attempt applied no changes. Reapplied the edits with one operation per file.
- Per the user's instruction, **no build, tests, app launch or installation was
  run for this change**. The existing release binary must be rebuilt to include it.
  The user will test URL restoration and `--install`.

## Follow-up: desktop icon correction — 2026-11-03

- User reported an old executable rejecting `--install`, then a missing icon.
- Rebuilt the current source; Cargo reported it was already up to date, so the
  missing-icon report could not be attributed solely to an outdated binary.
- Changed both generated desktop entries to reference the SVG's absolute path,
  removing dependence on icon-theme cache discovery. Kept desktop string escaping
  separate from executable argument quoting.
- Embedded the SVG into the GTK window as well, so direct launches can use it
  before installation. Wayland taskbar identity still uses the application-menu
  entry matching the GTK application ID.
- README explains rebuilding and rerunning `--install` to replace old shortcuts.
- `cargo fmt` and `cargo build --release --locked` completed successfully for this
  fix. No app launch, installer run or tests were performed; the user will check
  appearance after rerunning the updated installer.

## Follow-up: Wayland fallback icon — 2026-11-03

- User reports a W fallback icon after reinstalling. A targeted read confirmed
  both installed desktop entries exist with correct paths and permissions, and
  the installed SVG decodes successfully at 256 × 256. This rules out a missing
  SVG or incorrect launcher path in that installation; the exact compositor-side
  cause has not been confirmed.
- Set GLib's program name, GTK's program class and the application argv name to
  the same application ID as the installed desktop entry. Updated StartupWMClass
  to match. Embedded window pixels alone do not set a Wayland taskbar icon.
- Installer now renders a PNG with the existing GdkPixbuf dependency and uses its
  absolute path in the launchers. Retains the scalable SVG in the icon theme.
- `--install` refreshes the desktop database and KDE application cache using
  `update-desktop-database` and `kbuildsycoca6 --noincremental`, when available.
  These run only on an explicit installation, not during application startup.
- Existing application windows must be closed and reopened to pick up a new
  program identity. Installer output and README explain this; no reboot required
  under normal desktop operation.
- `cargo fmt` and `cargo build --release --locked` passed. No app launch,
  installer execution or tests were performed by the agent for this fix;
  appearance remains for the user's manual check.

## Follow-up: GTK4/WebKit 6, ad blocking, lighter processes — 2026-11-03

Measured the running GTK3 build while it played a video: hardware decoding was active
(i915 video engine ~6% busy), web process ~889 MiB PSS / ~19% CPU, UI process ~7% CPU,
and an idle second web process (~98 MiB) whose only notable thread was `ServiceWorker`.

- Installed `webkitgtk-6.0` (2.54.2) and ported to `webkit6` 0.6 / `gtk4` 0.11. The
  `gtk_v4_18` feature is required: `gtk4` 0.11.5 gates `Accessible` behind `v4_10`+,
  so `webkit6` fails to compile without it. `NetworkSession` replaces
  `WebsiteDataManager` with the same data/cache directories and cookie database, so
  existing logins carry over. WebKitGTK 6 always sandboxes web processes.
- GTK4 consumes WebKit's DMA-BUF frames in its GPU renderer instead of GTK3's cairo path.
- Shortcuts use a capture-phase `EventControllerKey`, matching the GTK3 behavior.
  Removed redundant fullscreen handlers: WebKit fullscreens the toplevel itself.
- Ad/tracker blocking via `UserContentFilterStore` with rules in
  `src/content-filter.json`. Compiled once to `$XDG_CACHE_HOME/youtube/content-filters`
  and reused; an FNV-1a hash of the rules triggers recompilation. The first page load
  waits for the filter (DNS for YouTube hosts is prefetched meanwhile). History/watch-time
  statistics endpoints are deliberately not blocked.
- Disabled the `ServiceWorkers` WebKit feature; the extra process no longer has a
  service worker and shrank to ~50 MiB. The remaining idle process is most likely
  the initial web process left after cross-site process swapping; keeping that
  isolation was preferred over saving ~50 MiB.
- Icons: GTK4 uses theme icon names only, so the SVG is no longer rendered at every
  start. Before `--install`, the embedded SVG is written once to the cache and added
  as an icon search path.
- Memory capping was offered and declined by the user.

Validation: `cargo fmt`, `cargo clippy --all-targets --locked -- -D warnings`,
`cargo test --locked` (3 passed) and `cargo build --release --locked` passed. A test
copy (separate app ID, temporary profile, autoplay allowed) loaded and played the
Blender test video with the i915 video engine active; the content filter compiled
(`ContentRuleList-ads`) with no errors. The user tried it and reported it fast.
A full old-vs-new benchmark was stopped at the user's request. The installed app was
updated with `--install`.

## Follow-up: open links in new windows — 2026-11-10

User request: right-click → **Open Link in New Window** did nothing useful, because
`create` always returned `None` and new-window navigations were loaded in place.

- Split window setup into `attach_window`, used for the first window and every new one.
- `create` now builds a WebKit *related view* (shares the network session, cookies,
  web context, content filter and web process) with the same `Settings`, wraps it in
  a new `ApplicationWindow`, and presents it on `ready-to-show`.
- The navigation allowlist still applies: `decide_policy` rejects disallowed
  `NewWindowAction` URIs and `create` re-checks the URI. Script popups without a user
  gesture remain blocked by `javascript_can_open_windows_automatically(false)`.
- Page-initiated `window.close()` closes that window. Ctrl+W closes the current window;
  Ctrl+Q now quits the application (all windows).
- `last-url` keeps the most recently navigated page across all windows; a relaunch
  restores one window.

Validation: `cargo fmt`, `cargo clippy --all-targets --locked -- -D warnings`,
`cargo test --locked` (3 passed), `cargo build --release --locked` passed. The
right-click flow needs interactive testing by the user.

## Follow-up: remember window size and position — 2026-11-10

- Wayland (and GTK4) gives applications no way to read or set window positions, so
  position is delegated to the compositor. On KDE, `--install` writes a KWin rule
  (group `io.github.medosolo.youtube` in `~/.config/kwinrulesrc`, exact window-class
  match on the Wayland app ID, `positionrule=4` = Remember) via `kreadconfig6`/
  `kwriteconfig6`, keeps any other rules in the `General/rules` list, and calls
  `qdbus6 org.kde.KWin /KWin reconfigure`. Without Plasma 6 tools it is skipped.
- The app saves `width height maximized` to `$XDG_DATA_HOME/youtube/window-state` on
  each window's close request, using GTK's default size (the unmaximized size while
  maximized). New windows start from it; values are clamped to sane bounds.
- Ctrl+Q now closes every window instead of `Application::quit`, so close requests
  run and the size is saved; the application exits after the last window closes.
- Backed up `~/.config/kwinrulesrc` (it had no rules) before running the installer.

Validation: `cargo fmt`, strict Clippy, `cargo test --locked` (3 passed) and the
release build passed; `--install` wrote the rule shown above and KWin reconfigured.
Restored position/size after relaunch needs the user's interactive check.

### Fix: restored size was the old default — 2026-11-10

User reported windows reopening at roughly 80% of the closed size. The saved state was
`1200 800 0`: GTK4 does **not** update `default-width/height` when the user resizes, so
`default_size()` returned the initial default. Now the current `width()/height()` is
saved; while maximized the previous normal size is kept, and fullscreen saves nothing.
Display scale was 1 (1920×1080), so scaling was not a factor.

Verified with a temporary profile, driving the window through a KWin script: set the
frame to 1500×950 at (120, 60), closed it (saved `1500 922 0`; KWin adds a 28 px
title bar), relaunched: frame 1500×950 at (120, 60), so size and position both restored.

## Follow-up: window size/position memory removed — 2026-11-20

At the user's request (too much code for the benefit), removed the `window-state`
file, the close-request handler and the installer's KWin position rule. Ctrl+Q is
back to `Application::quit`. Restored the user's original empty `kwinrulesrc` from the
backup taken before the rule was added, reconfigured KWin, and deleted the saved
`window-state`. Windows open at 1200 × 800 and KWin places them. fmt, strict Clippy,
tests (3 passed) and the release build passed.

## Slowness report and updates — 2026-11-20

User reported the app being much slower today without changes on their side.

- System updates this morning: Mesa 26.2.6 → 26.3.1, WebKitGTK 2.54.2 → 2.54.3, FFmpeg
  9.1; GStreamer (incl. `gst-plugin-va`) 1.28.9 rebuilds the day before; kernel 7.3.5.
- Checked after the updates: `vainfo` (iHD 26.3.5) lists AV1/VP9/H.264 decode;
  a 1080p H.264 stream decoded through `vah264dec` without error; the app's UI and
  web processes load Mesa and open the Intel GPU, so rendering is still on the GPU.
- Found the system power profile set to **power-saver** while on AC power, which
  throttles CPU/GPU; the YouTube page process uses ~1 core while loading a page.
- A test launch under an isolated `dbus-run-session` replaced the session's
  accessibility-bus socket and left it dead (caused by the test, not related to the
  slowness). Restarted `at-spi-dbus-bus.service` and verified it responds. Avoid
  `dbus-run-session` for future tests here.
- Updates: `pacman -Syu` (flex, luajit; no pending updates afterwards); `cargo update`
  (18 patch updates incl. glib/gio 0.22.11; `target-lexicon` held back by a build
  dependency). Rust 1.100.0 and `webkit6` 0.6.1 are current.
- fmt, strict Clippy, tests (3 passed), release build and `--install` passed.

## Follow-up: app-side responsiveness — 2026-11-20

User asked for speed-ups in the app/launch only, keeping their power-saver profile and
system configuration untouched (no ananicy rules or power-profile changes).

- `raise_priority()` calls `setpriority(PRIO_PROCESS, 0, -4)` (new `libc` dependency)
  before GTK starts threads. The user's `RLIMIT_NICE` is 31 (audio group, −11 floor),
  so no root is needed; failure is ignored. Verified on the live app: UI-process
  threads, the network process main thread and the page process main thread
  (`WebKitWebProces`: JS/DOM/layout) plus GStreamer `appsrc` threads run at −4. WebKit
  sets `SCHED_RESET_ON_FORK` in its child processes, so threads they create later
  (compositor, scrolling, JIT, GC helpers) reset to 0; WebKit's disk/trace threads
  stay at 19. Renicing those from outside would need ananicy-style polling; not done.
  Nice only matters under CPU contention, it does not raise clock speeds.
- DNS prefetch extended to `yt3.ggpht.com` (avatars) and `www.gstatic.com`.
- Content filter now hides `#cinematics` / `#cinematics-container` (Ambient mode's
  blurred canvas). Recompiled automatically via the rules hash.
- fmt, strict Clippy, tests (3 passed), release build and `--install` passed.

## Simplification — 2026-11-20

User asked for the simplest possible code: single-threaded, no background tasks, no
extras. The Rust code runs entirely on GTK's main loop (WebKit's own processes and
threads are outside the app's control). Removed:

- `raise_priority()` and the `libc` dependency (nice −4).
- The `WEBKIT_GST_DMABUF_SINK_DISABLED` workaround: the frozen-picture bug still
  occurred with it, so it was not the fix. (The OpenGL renderer override had already
  been reverted for the same reason; GTK's default Vulkan renderer is used.)
- DNS prefetching.
- The icon fallback written to the cache (`ensure_icon`); the installed icon theme
  provides the icon.
- The async filter task with the FNV rules hash and stamp file. The rules are now
  compiled with one `UserContentFilterStore::save` callback per launch, which adds the
  filter and then loads the page. Deleted the stale `rules-hash` and cached icon.

Kept: ad/tracker filter (incl. Ambient-mode hiding), service workers disabled (fewer
background processes), new windows, last-page restore, navigation allowlist, shortcuts.
fmt, strict Clippy, tests (3 passed), release build and `--install` passed.

Open issue: after losing focus or idling, the page can stop updating (stale picture,
audio continues, clicks/cursor unresponsive) until it recovers. Not CPU saturation
(all threads idle during the stall), not the GTK renderer, not the DMA-BUF video sink.
A run with `WAYLAND_DEBUG=client` logging was started to capture it.

## Freeze investigation, ad blocking removed, resume time — 2026-12-02

Symptom (reproducible): 10–20 s into a video, or after enlarging it, the page stops
reacting to the mouse (hover, thumbnails, clicks on videos, search) and the cursor
glitches, while the video keeps playing. The masthead profile button still worked.

Ruled out with measurements:
- No deadlock: stack traces (`eu-stack`) of the UI and page processes showed every
  thread idle in its event loop during the freeze.
- Compositor/frames: a `WAYLAND_DEBUG=client` capture showed KWin's frame callbacks
  and the app's ~30 fps commits continuing, and pointer motion still arriving.
- GTK renderer (Vulkan vs OpenGL), the DMA-BUF video sink, and IBus
  (`GTK_IM_MODULE=simple`) — the freeze occurred with each changed.
- `WEBKIT_DISABLE_DMABUF_RENDERER=1` made the page process crash at start.
- No pen/touchscreen devices (only a touchpad), so stray tablet events are excluded.

Since input reached the page and some controls still responded, the leading theory was
an invisible overlay (for example YouTube's anti-adblock dialog backdrop) triggered by
the ad filter. The user has YouTube Premium and asked to remove ad blocking entirely:
deleted `src/content-filter.json`, the `UserContentFilterStore`/`UserContentManager`
code (incl. Ambient-mode hiding) and the cached `content-filters`. The page now loads
immediately. A test build with an empty rule list is being tested to confirm.

New: resume playback position. On a window's close request the app evaluates
`#movie_player video` `currentTime` and saves the watch URL with `t=<s>s`
(`with_start_time`, unit-tested), then closes; a 0.5 s timeout closes the window even
if the page does not answer. Ctrl+Q closes every window (so each saves) instead of
`Application::quit`. `last-url` writing moved into `save_last_url`.

`cargo update` (5 patch updates). fmt, strict Clippy, tests (4 passed), release build
and `--install` passed.

### Freeze resolved — 2026-12-02 (conclusion later corrected, see 2026-12-04)

With the ad filter removed, the user reports the freeze is gone. Conclusion: the
content-blocker rules (blocked ad endpoints and/or hidden ad elements) left YouTube's
page in a state where an invisible element captured most pointer input after playback
started (only masthead controls stayed clickable). No WebKit, GTK, driver or input
method workaround is needed.

## Repository — 2026-12-02

- Published as `youtube-rs` (SHA-256 object format) at
  `git@github.com:emad-ramlawi/youtube-rs.git`. Commits use the GitHub no-reply address.
- README states the project is unofficial and not affiliated with Google/YouTube;
  LICENSE copyright set to emad-ramlawi. Licenses checked: the app is MIT; all 71 Rust
  crates are MIT/Apache-2.0/Unlicense/Unicode; WebKitGTK, GTK4, GLib, libsoup and
  GStreamer are LGPL/BSD system libraries linked dynamically and not redistributed.
- Secret scan before the first push: no credentials, tokens or keys; user data
  (cookies, `last-url`) lives in `~/.local/share/youtube`, outside the repository.
- Documentation pass: README gained a feature list, clone and uninstall instructions,
  corrected the multi-window and icon descriptions; `--help` mentions resume time;
  `Cargo.toml` has the one-line description and repository URL.

## Real cause of the input freeze: threaded scrolling — 2026-12-04

The freeze returned after WebKitGTK 2.54.4 was installed, so the ad filter was not the
cause (removing it only made the trigger rarer). The user noticed scrolling down
triggers it. Diagnosed with a temporary instrumented build (kept out of the repo) that
counted GTK input events, injected a page script counting DOM `mousemove`/`mousedown`,
and on demand ran JavaScript in the stuck page:

- GTK received +104 motion events while the page received 0; WebKit still reported
  the web process responsive; no dialog, overlay or pointer lock in the DOM.
- `document.elementFromPoint` returned only `HTML`, even over the fixed masthead.
- `requestAnimationFrame` fired **0 times in 1 s**, while `setTimeout` still worked:
  the page's rendering updates had stopped. WebKit dispatches mouse moves with
  rendering updates, so input queued forever; video kept playing because it is
  composited separately.

WebKit feature list checked: `ThreadedScrolling` (default on), `AsyncFrameScrolling`,
`AsyncOverflowScrolling`, `MomentumScrollingAnimator`, `ScrollAnimator`. Disabling
`ThreadedScrolling` alone fixed it in the user's scroll testing. 2.54.4's changelog
has no related entry; the bug is upstream WebKitGTK.

Guarding against regressions: features are disabled from one list,
`DISABLED_FEATURES`; a unit test asserts each exists in the installed WebKit, and the
app prints a startup `WARNING` if one is missing (instead of silently doing nothing).
README has a Troubleshooting section with the proven diagnosis.

Same day:
- Public IP in the window title: after each full page load,
  `call_async_javascript_function` fetches `https://api.ipify.org` from the page, so
  the request takes the WebKit network process route, the same one YouTube traffic
  uses (VPN split-tunnel rules may treat it differently from the UI process). Only a
  value that parses as `IpAddr` is shown.
- Window position/size: `--install` writes KWin rule `io.github.medosolo.youtube`
  (`positionrule=4`, `sizerule=4`, Remember) and reconfigures KWin; no app code.
- Cleanup: `cargo clean` (6.2 GiB incl. old GTK3-era artifacts and November probe
  files), removed the stale `serviceworkers` data and `CacheStorage`; temporary debug
  build and logs in `/tmp` deleted.
- fmt, strict Clippy, 5 tests, clean release rebuild and `--install` passed.

## Fix: half-screen windows reopened short — 2026-12-04

KWin's "Remember" size rule stored nothing for snapped windows (no `size=` value was
ever written), so a right-half window reopened at the app default 1200 × 800 at the
remembered x, short and partly off-screen. Size is now the app's job again:
`save_window_size` writes `width height maximized` (current `width()/height()`, since
GTK4 does not update the default size; previous normal size kept while maximized;
nothing saved in fullscreen) on the first close request, and `read_window_size` sets
the default size/maximized for new windows. The KWin rule keeps `positionrule=4` only;
`--install` deletes the old `sizerule`.

Verified through a KWin script: frame set to 960 × 1042 at (960, 0), closed (saved
`960 1014 0`, KWin adds a 28 px title bar; video time saved too), relaunched → frame
960 × 1042 at (960, 0) with the IP in the title. fmt, strict Clippy, 5 tests passed.
