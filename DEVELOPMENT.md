# Development notes

Technical notes for `youtube-rs`: how it is built, why, and what was verified. The
original day-by-day log is preserved in the git history.

## Architecture

- Rust, GTK4 and WebKitGTK 6.0 through the `webkit6` crate (feature `gtk_v4_18` is
  required: `gtk4` 0.11 only exposes `Accessible`, which `webkit6` needs, with a
  `v4_10`+ feature). No frontend bundle, local server, IPC bridge or bundled engine.
- All app code runs on GTK's main loop. Asynchronous steps are single callbacks:
  reading the playback time on close, and, after each full page load, the
  public-IP lookup and the autoplay check (page-side, gives up after 10 s).
  WebKit's own network, web and media processes and threads are outside the app.
- One `NetworkSession` (persistent data/cache directories, SQLite cookie store) and
  one `WebContext` (cache model `DocumentBrowser`). New windows use WebKit *related
  views*, which share the session, settings and web process.
- `src/main.rs`: app, windows, navigation policy, state files, WebKit settings.
  `src/install.rs`: `--install` (binary, menu entry, Desktop shortcut, icons, KWin rule).

## Behavior and decisions

| Area | Implementation | Why |
| --- | --- | --- |
| GPU | `HardwareAccelerationPolicy::Always`; GTK's default renderer (Vulkan) | WebKit renders with Skia on the GPU and hands DMA-BUF frames to GTK |
| Video decoding | Left to WebKit/GStreamer (VA-API decoders are ranked first) | No codec forcing needed; verified active below |
| Navigation | Only HTTPS `youtube.com` and subdomains on port 443, plus exact `accounts.google.com` and `consent.google.com` | YouTube-only window that still allows Google sign-in. URLs are parsed with GLib: host boundaries, credentials and ports are checked (unit-tested) |
| Subresources | Unrestricted | Video, images and scripts come from Google CDN hosts |
| New windows | `create` builds a related view in a new window; allowed URLs only; script popups need a user gesture | Right-click **Open Link in New Window** |
| Downloads, permissions | Downloads cancelled; all permission requests denied | Not needed by a player |
| Last page | `last-url` written on every URI change (incl. YouTube's pushState navigation); sign-in/consent/redirect URLs are not saved | Reopen where you were |
| Playback time | On the first close request, read `#movie_player video` `currentTime` and save the watch URL with `t=<s>s`; a 0.5 s timeout closes the window anyway | Resume at the second you stopped, without a stuck page blocking close |
| Ctrl+Q | Closes every window (instead of `Application::quit`) | So each window runs its close request and saves |
| Window size | Saved by the app on close (`window-size`: current `width()/height()`; previous normal size kept while maximized; nothing in fullscreen) | GTK4 does not update the default size on resize; KWin does not remember snapped sizes |
| Window position | KWin rule from `--install`: exact app-ID match, `positionrule=4` (Remember) | Wayland apps cannot set their position |
| Title bar | GTK `HeaderBar` (client-side): Back and Forward buttons, app icon, ellipsized page title (center), IP label (`dim-label`, end). `icon` is removed from the bar's decoration layout so the icon sits after the arrows. The title label has no `title` style class: the Breeze theme draws that ~1.4× the system font |  KDE's server-side title bar cannot hold app buttons. GTK hides the bar in fullscreen |
| Back/Forward buttons | `nav_button()`: `go_back()` / `go_forward()`; `update_arrows()` sets sensitivity from `can_go_back()` / `can_go_forward()` on every URI change and load event; `can_focus(false)` | webkit6 does not bind `BackForwardList::changed`; URI notifications also cover YouTube's pushState navigation. No focus, so Space keeps controlling the video |
| Public IP | Fetched by the page from `https://api.ipify.org` after each full load; only a valid `IpAddr` is shown, in the bar and in the window (taskbar) title | The page's request uses WebKit's network route, which split-tunnel VPN rules may treat differently from the app process |
| Back/forward cache | `enable_page_cache(false)` | Avoid keeping whole inactive documents |
| Autoplay | `media_playback_requires_user_gesture(false)` and `WebsitePolicies` autoplay `Allow` (WebKit's default only allows muted autoplay). After each full load of a watch page, `AUTOPLAY_JS` calls the player's `playVideo()` if it is still unstarted (-1) or cued (5) | Reopened videos continue. YouTube's own autoplay does not always start. Known: YouTube's player sometimes calls `pauseVideo()` itself ~5 s after start (traced to its own code, not WebKit); left alone rather than fought. YouTube stores mute in `localStorage` `yt-player-volume` when it falls back to muted autoplay, and `unMute()` from a script is not persisted, so the app never touches the volume |
| Ads | None blocked; the page is not modified | The user has YouTube Premium; a content filter also coincided with input problems (see below) |

## WebKit workarounds

Disabled through `DISABLED_FEATURES` in `src/main.rs`. The unit test
`disabled_webkit_features_still_exist` fails, and the app shows a modal warning dialog
(plus a stderr `WARNING`) at startup, if a WebKit update removes or renames one of them.
The dialog matters because the app is normally started from the menu, without a
terminal.

### `ThreadedScrolling` — input freeze after scrolling

Symptom (WebKitGTK 2.54.3 and 2.54.4): after scrolling with the touchpad, often 10–20 s
into a video, the page stopped reacting to the mouse (hover, clicking videos,
search, thumbnails loading) and the cursor glitched; the video kept playing.

Diagnosis with a temporary instrumented build (not committed) that counted GTK input
events, injected a page script counting DOM mouse events, and ran JavaScript in the
stuck page on demand:

- GTK received +104 pointer-motion events while the page received 0; WebKit still
  reported the web process as responsive; no dialog, overlay or pointer lock.
- `document.elementFromPoint` returned only `HTML`, even over the fixed masthead.
- `requestAnimationFrame` fired **0 times in 1 s** while `setTimeout` still ran: the
  page's rendering updates had stopped. WebKit dispatches mouse moves with rendering
  updates, so input queued forever; video kept playing because it is composited
  separately.

Disabling `ThreadedScrolling` (scrolling on the main thread) fixed it in repeated
scroll testing. Related features left enabled: `AsyncFrameScrolling`,
`AsyncOverflowScrolling`, `MomentumScrollingAnimator`, `ScrollAnimator`.

Ruled out before the cause was found (no effect, or worse):

| Tried | Result |
| --- | --- |
| GTK OpenGL renderer instead of Vulkan | Still froze |
| `WEBKIT_GST_DMABUF_SINK_DISABLED=1` (2.54.3 changed this sink) | Still froze |
| Bypassing IBus with `GTK_IM_MODULE=simple` | Still froze |
| `WEBKIT_DISABLE_DMABUF_RENDERER=1` | Web process crashed at start |
| CPU saturation | Ruled out: all threads idle during the freeze |
| Deadlock | Ruled out: stack traces showed every thread idle in its event loop |
| Compositor frame callbacks | Ruled out: `WAYLAND_DEBUG` showed frames and pointer events still flowing |
| Pen/touchscreen stray events | No such devices (touchpad only) |
| Removing the ad content filter | Made the freeze rarer, but it returned with 2.54.4 |

### `ServiceWorkers`

YouTube's service worker otherwise keeps an extra ~100 MiB web process alive. Offline
and push features are not used; pages load normally without it.

## Verification

Run after changes and after WebKit updates:

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked        # URL policy, start-time URLs, WebKit feature guard
cargo build --release --locked
```

Measured on the development machine (Intel Iris Xe, KDE Plasma Wayland, WebKitGTK 2.54):

- Hardware decoding: the i915 video engine was active during playback; a GStreamer
  log showed `vavp9dec` negotiating DMA-BUF NV12 output. Rendering processes load
  Mesa and use the GPU.
- Memory: the YouTube page process used roughly 0.9 GiB PSS while playing (a single
  snapshot, not a benchmark). Release binary: about 480 KiB, stripped.
- Window restore: a right-half window (frame 960 × 1042 at x = 960) closed and
  reopened at the same frame; `window-size` held `960 1042 0` (with the app's own
  title bar the saved size is the whole window). The video time was saved alongside.
- Title bar: hidden in fullscreen and back on leaving it (KWin-scripted check).
- Resume: closing during a video saved `…watch?v=…&t=<seconds>s` and the next launch
  opened at that time.
- Public IP: the title bar showed the address seen on the page's network route.
- Autoplay: after reopening, the app's audio stream was uncorked and unmuted
  (`pactl list sink-inputs`) and the player reported state 1 (playing). Some runs
  stayed unstarted for ~5 s before the safety net started them.
- Self-pause: a temporary build that wrapped `HTMLMediaElement.prototype.pause`
  recorded the stack; it came from the player's own `pauseVideo()` in YouTube's
  `base.js`, intermittently, ~5 s after start. Not reproducible on every launch.
- Muted start: caused once by WebKit's default muted-only autoplay, which made
  YouTube save `muted:true`; fixed by the `Allow` policy (the saved value was reset
  by hand).

## Licensing and naming

The app is MIT. Rust crates are MIT, Apache-2.0, Unlicense or Unicode licensed.
WebKitGTK, GTK4, GLib, libsoup and GStreamer are LGPL/BSD system libraries, linked
dynamically and not redistributed. The project is named `youtube-rs` and the README
states it is unofficial and not affiliated with Google or YouTube.

## History

- **2026-11-03** First version: Rust + GTK3 + WebKitGTK 4.1, YouTube-only navigation,
  Google sign-in hosts, persistent profile, last-page restore, `--install`.
- **2026-11-03** Ported to GTK4 + WebKitGTK 6.0; service workers disabled.
- **2026-11-10** Open Link in New Window.
- **2026-11-20** Simplified: removed experiments (CPU priority, DNS prefetch, icon
  fallback, renderer and video-sink overrides).
- **2026-12-02** Ad blocking removed (Premium); playback-time resume; published as
  `youtube-rs`.
- **2026-12-04** Input freeze fixed by disabling `ThreadedScrolling`, with a test guard;
  public IP in the title; window size saved by the app and position by a KWin rule.
- **2026-12-05** App-drawn title bar with Back/Forward buttons, icon, page title and
  IP; title at the system font size; autoplay with sound on open.
